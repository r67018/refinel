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
    topo_sort_deriveds, verify_app_for_target,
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

    // 3. RefinelLogic.kt (ONLY emitted when app uses pure functions / compound types)
    if app.needs_logic_support() {
        files.insert("RefinelLogic.kt".to_string(), emit_logic_file(app)?);
    }

    // 3b. RefinelIcon.kt, RefinelAnimation.kt, RefinelLayout.kt, and RefinelImage.kt (if needed)
    files.insert("RefinelIcon.kt".to_string(), emit_icons_file());
    files.insert("RefinelAnimation.kt".to_string(), emit_animation_file());
    files.insert("RefinelLayout.kt".to_string(), emit_layout_file());
    if app_uses_image(app) {
        files.insert("RefinelImage.kt".to_string(), emit_image_file());
    }
    if app_image_needs_internet(app)
        && !permissions.iter().any(|p| p == "android.permission.INTERNET")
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

fn emit_layout_file() -> String {
    r#"import android.graphics.BlurMaskFilter
import android.graphics.RectF
import android.os.Build
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Paint
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.toArgb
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

@Composable
fun RefinelChevronIcon(
    expanded: Boolean,
    tint: Color,
    modifier: Modifier = Modifier,
) {
    val angle by animateFloatAsState(
        targetValue = if (expanded) 90f else 0f,
        animationSpec = tween(durationMillis = 220, easing = CubicBezierEasing(0.4f, 0f, 0.2f, 1f)),
        label = "refinelChevron",
    )
    Canvas(
        modifier = modifier
            .size(14.dp)
            .graphicsLayer { rotationZ = angle },
    ) {
        val w = size.width
        val h = size.height
        val path = Path().apply {
            moveTo(w * 0.36f, h * 0.22f)
            lineTo(w * 0.68f, h * 0.50f)
            lineTo(w * 0.36f, h * 0.78f)
        }
        drawPath(
            path = path,
            color = tint,
            style = Stroke(width = 2.dp.toPx(), cap = StrokeCap.Round, join = StrokeJoin.Round),
        )
    }
}

fun Modifier.refinelDropShadow(
    color: Color,
    offsetX: Dp = 0.dp,
    offsetY: Dp = 4.dp,
    blurRadius: Dp = 12.dp,
    spread: Dp = 0.dp,
    topLeft: Dp = 0.dp,
    topRight: Dp = 0.dp,
    bottomRight: Dp = 0.dp,
    bottomLeft: Dp = 0.dp,
): Modifier = this.drawBehind {
    val dx = offsetX.toPx()
    val dy = offsetY.toPx()
    val blurPx = blurRadius.toPx().coerceAtLeast(0f)
    val s = spread.toPx()
    val shadowW = size.width + s * 2f
    val shadowH = size.height + s * 2f
    if (shadowW <= 0f || shadowH <= 0f) return@drawBehind
    val tl = (topLeft.toPx().coerceAtLeast(0f) + s).coerceAtLeast(0f)
    val tr = (topRight.toPx().coerceAtLeast(0f) + s).coerceAtLeast(0f)
    val br = (bottomRight.toPx().coerceAtLeast(0f) + s).coerceAtLeast(0f)
    val bl = (bottomLeft.toPx().coerceAtLeast(0f) + s).coerceAtLeast(0f)
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
        drawIntoCanvas { canvas ->
            val paint = Paint()
            val fwPaint = paint.asFrameworkPaint().apply {
                isAntiAlias = true
                this.color = color.toArgb()
                if (blurPx > 0.5f) {
                    maskFilter = BlurMaskFilter(blurPx, BlurMaskFilter.Blur.NORMAL)
                }
            }
            val path = android.graphics.Path()
            val radii = floatArrayOf(tl, tl, tr, tr, br, br, bl, bl)
            path.addRoundRect(
                RectF(dx - s, dy - s, size.width + dx + s, size.height + dy + s),
                radii,
                android.graphics.Path.Direction.CW,
            )
            canvas.nativeCanvas.drawPath(path, fwPaint)
        }
    } else {
        val layers = 4
        for (i in layers downTo 1) {
            val layerSpread = blurPx * (i.toFloat() / layers.toFloat())
            val totalW = shadowW + layerSpread
            val totalH = shadowH + layerSpread
            if (totalW <= 0f || totalH <= 0f) continue
            val layerAlpha = (color.alpha / (layers * 1.4f)) * ((layers - i + 1).toFloat() / layers.toFloat())
            val corner = (maxOf(tl, tr, br, bl) + layerSpread * 0.5f).coerceAtLeast(0f)
            drawRoundRect(
                color = color.copy(alpha = layerAlpha.coerceIn(0f, 1f)),
                topLeft = Offset(dx - s - layerSpread * 0.5f, dy - s - layerSpread * 0.5f),
                size = Size(totalW, totalH),
                cornerRadius = CornerRadius(corner, corner),
            )
        }
    }
}

fun refinelApplyTextTransform(text: String, mode: String): String {
    return when (mode.trim().trimStart(':').lowercase(java.util.Locale.ROOT)) {
        "uppercase" -> text.uppercase()
        "lowercase" -> text.lowercase()
        "capitalize" -> {
            val out = StringBuilder(text.length)
            var capitalizeNext = true
            var i = 0
            while (i < text.length) {
                val cp = text.codePointAt(i)
                val step = Character.charCount(cp)
                if (capitalizeNext && Character.isLetter(cp)) {
                    out.append(String(Character.toChars(cp)).uppercase())
                    capitalizeNext = false
                } else {
                    out.appendCodePoint(cp)
                    capitalizeNext = !Character.isLetterOrDigit(cp) && cp != '\''.code
                }
                i += step
            }
            out.toString()
        }
        else -> text
    }
}

fun refinelTruncateScalars(text: String, maxScalars: Int): String {
    val limit = maxScalars.coerceAtLeast(0)
    if (limit == 0) return ""
    val count = text.codePointCount(0, text.length)
    if (count <= limit) return text
    val endIdx = text.offsetByCodePoints(0, limit)
    return text.substring(0, endIdx)
}

fun refinelIsAllowedExternalUrl(url: String): Boolean {
    val trimmed = url.trim()
    if (trimmed.isEmpty() || trimmed.any { it.isISOControl() }) return false
    val lower = trimmed.lowercase()
    return when {
        lower.startsWith("http://") -> {
            val rest = lower.removePrefix("http://")
            rest.isNotEmpty() && !rest.startsWith("/")
        }
        lower.startsWith("https://") -> {
            val rest = lower.removePrefix("https://")
            rest.isNotEmpty() && !rest.startsWith("/")
        }
        lower.startsWith("mailto:") -> lower.removePrefix("mailto:").isNotEmpty()
        lower.startsWith("tel:") -> lower.removePrefix("tel:").isNotEmpty()
        else -> false
    }
}
"#
    .to_string()
}

fn view_uses_image(node: &ViewNode) -> bool {
    if node.kind == ViewKind::Image {
        return true;
    }
    node.children.iter().any(view_uses_image)
}

fn app_uses_image(app: &App) -> bool {
    app.screens.iter().any(|s| view_uses_image(&s.view))
}

fn prop_src_needs_internet(app: &App, val: &PropValue) -> bool {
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

fn view_image_needs_internet(app: &App, node: &ViewNode) -> bool {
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

fn app_image_needs_internet(app: &App) -> bool {
    app.screens
        .iter()
        .any(|s| view_image_needs_internet(app, &s.view))
}

fn emit_image_file() -> String {
    r#"import android.graphics.BitmapFactory
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/**
 * Refinel image renderer supporting local Android assets, drawable fallback, and remote HTTP(S) URLs.
 *
 * Asset & Network Contract:
 * 1. `http://` and `https://` sources are fetched asynchronously on `Dispatchers.IO` via
 *    `HttpURLConnection` and decoded with `BitmapFactory.decodeStream`.
 * 2. Local paths (e.g. `:asset/<name>` or `"assets/hero.png"`):
 *    - Primary: Android app assets at `src/main/assets/<relative-path>` via `context.assets.open(...)`.
 *    - Fallback: sanitized Android drawable resource (`File(src).nameWithoutExtension`, lowercased,
 *      non-`[a-z0-9_]` replaced with `_`).
 * 3. While loading or if missing, renders a neutral placeholder box carrying `alt` contentDescription.
 */
@Composable
fun RefinelImage(
    src: String,
    alt: String = "",
    contentScale: ContentScale = ContentScale.Crop,
    modifier: Modifier = Modifier,
) {
    val context = LocalContext.current
    var bitmap by remember(src) { mutableStateOf<ImageBitmap?>(null) }

    LaunchedEffect(src, context) {
        bitmap = withContext(Dispatchers.IO) {
            val trimmed = src.trim()
            if (trimmed.isEmpty()) {
                null
            } else {
                val lower = trimmed.lowercase()
                if (lower.startsWith("http://") || lower.startsWith("https://")) {
                    var connection: HttpURLConnection? = null
                    try {
                        connection = (URL(trimmed).openConnection() as? HttpURLConnection)?.apply {
                            connectTimeout = 15000
                            readTimeout = 15000
                            instanceFollowRedirects = true
                        }
                        connection?.inputStream?.use { stream ->
                            BitmapFactory.decodeStream(stream)?.asImageBitmap()
                        }
                    } catch (_: Exception) {
                        null
                    } finally {
                        connection?.disconnect()
                    }
                } else {
                    var cleanPath = trimmed
                    while (cleanPath.startsWith("./") || cleanPath.startsWith("/")) {
                        cleanPath = cleanPath.removePrefix("./").removePrefix("/")
                    }
                    val fromAssets = if (cleanPath.isNotEmpty()) {
                        try {
                            context.assets.open(cleanPath).use { stream ->
                                BitmapFactory.decodeStream(stream)?.asImageBitmap()
                            }
                        } catch (_: Exception) {
                            null
                        }
                    } else {
                        null
                    }
                    if (fromAssets != null) {
                        fromAssets
                    } else {
                        val resName = File(trimmed)
                            .nameWithoutExtension
                            .lowercase()
                            .replace(Regex("[^a-z0-9_]"), "_")
                        if (resName.isNotEmpty()) {
                            val resId = context.resources.getIdentifier(
                                resName,
                                "drawable",
                                context.packageName,
                            )
                            if (resId != 0) {
                                BitmapFactory.decodeResource(context.resources, resId)
                                    ?.asImageBitmap()
                            } else {
                                null
                            }
                        } else {
                            null
                        }
                    }
                }
            }
        }
    }

    val loaded = bitmap
    if (loaded != null) {
        Image(
            bitmap = loaded,
            contentDescription = alt.ifEmpty { null },
            contentScale = contentScale,
            modifier = modifier,
        )
    } else {
        Box(
            modifier = modifier
                .background(Color.Gray.copy(alpha = 0.12f))
                .semantics {
                    if (alt.isNotEmpty()) {
                        this.contentDescription = alt
                    }
                },
        )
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
    out.push_str("    val defaultSurface: Color\n");
    out.push_str("        @Composable get() = dynamicColor(light = \"#FFFFFF\", dark = \"#1C1C1E\")\n");
    out.push_str("    val defaultAccent: Color\n");
    out.push_str("        @Composable get() = dynamicColor(light = \"#2563EB\", dark = \"#3B82F6\")\n");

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
    val y: Float,
    val scale: Float = 1f,
    val rotation: Float = 0f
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
    val y: Float,
    val scale: Float = 1f,
    val rotation: Float = 0f
)

private fun refinelFrameAtProgress(
    keyframes: List<RefinelKeyframe>,
    curve: RefinelCubicBezier,
    progress: Float
): RefinelResolvedFrame {
    val first = keyframes.firstOrNull() ?: return RefinelResolvedFrame(1f, 0f, 0f, 1f, 0f)
    val last = keyframes.last()
    val percent = progress.coerceIn(0f, 1f) * 100f
    if (percent <= first.atPercent) {
        return RefinelResolvedFrame(
            first.opacity.coerceIn(0f, 1f),
            first.x,
            first.y,
            first.scale.coerceAtLeast(0f),
            first.rotation
        )
    }
    if (percent >= last.atPercent) {
        return RefinelResolvedFrame(
            last.opacity.coerceIn(0f, 1f),
            last.x,
            last.y,
            last.scale.coerceAtLeast(0f),
            last.rotation
        )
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
        y = from.y + (to.y - from.y) * eased,
        scale = (from.scale + (to.scale - from.scale) * eased).coerceAtLeast(0f),
        rotation = from.rotation + (to.rotation - from.rotation) * eased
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
        scaleX = frame.scale
        scaleY = frame.scale
        rotationZ = frame.rotation
    }
}
"#
    .to_string()
}

fn emit_icons_file() -> String {
    let mut out = String::new();
    out.push_str("import androidx.compose.foundation.Canvas\n");
    out.push_str("import androidx.compose.runtime.Composable\n");
    out.push_str("import androidx.compose.runtime.remember\n");
    out.push_str("import androidx.compose.ui.Modifier\n");
    out.push_str("import androidx.compose.foundation.layout.size\n");
    out.push_str("import androidx.compose.ui.geometry.Offset\n");
    out.push_str("import androidx.compose.ui.graphics.Color\n");
    out.push_str("import androidx.compose.ui.graphics.Path\n");
    out.push_str("import androidx.compose.ui.graphics.StrokeCap\n");
    out.push_str("import androidx.compose.ui.graphics.StrokeJoin\n");
    out.push_str("import androidx.compose.ui.graphics.drawscope.Fill\n");
    out.push_str("import androidx.compose.ui.graphics.drawscope.Stroke\n");
    out.push_str("import androidx.compose.ui.graphics.drawscope.scale\n\n");
    out.push_str("data class RefinelIconShape(val pathData: String, val filled: Boolean = false)\n\n");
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
    out.push_str("fun RefinelVectorIcon(pathData: String, size: androidx.compose.ui.unit.Dp, color: Color, modifier: Modifier = Modifier, filled: Boolean = false) {\n");
    out.push_str("    val path = remember(pathData) { refinelLucidePath(pathData) }\n");
    out.push_str("    Canvas(modifier.then(Modifier.size(size))) {\n");
    out.push_str("        val factor = this.size.minDimension / 24f\n");
    out.push_str("        scale(factor, pivot = Offset.Zero) {\n");
    out.push_str("            if (filled) {\n");
    out.push_str("                drawPath(path, color, style = Fill)\n");
    out.push_str("            } else {\n");
    out.push_str("                drawPath(path, color, style = Stroke(width = 2f, cap = StrokeCap.Round, join = StrokeJoin.Round))\n");
    out.push_str("            }\n");
    out.push_str("        }\n");
    out.push_str("    }\n");
    out.push_str("}\n\n");
    out.push_str("@Composable\n");
    out.push_str("fun RefinelVectorIcon(shapes: List<RefinelIconShape>, size: androidx.compose.ui.unit.Dp, color: Color, modifier: Modifier = Modifier) {\n");
    out.push_str("    val parsed = remember(shapes) { shapes.map { refinelLucidePath(it.pathData) to it.filled } }\n");
    out.push_str("    Canvas(modifier.then(Modifier.size(size))) {\n");
    out.push_str("        val factor = this.size.minDimension / 24f\n");
    out.push_str("        scale(factor, pivot = Offset.Zero) {\n");
    out.push_str("            for ((path, filled) in parsed) {\n");
    out.push_str("                if (filled) {\n");
    out.push_str("                    drawPath(path, color, style = Fill)\n");
    out.push_str("                } else {\n");
    out.push_str("                    drawPath(path, color, style = Stroke(width = 2f, cap = StrokeCap.Round, join = StrokeJoin.Round))\n");
    out.push_str("                }\n");
    out.push_str("            }\n");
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
            out.push_str("    suspend fun get(context: Context, key: String): RefinelOption<String> {\n");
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
        out.push_str("            val intent = Intent(Intent.ACTION_VIEW, Uri.parse(trimmed)).apply {\n");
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
        out.push_str("        java.util.UUID.randomUUID().toString().lowercase(java.util.Locale.ROOT)\n");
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

fn app_uses_store(app: &App) -> bool {
    !app.states.is_empty()
        || !app.derived.is_empty()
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
    let need_private_accessors = !app.actions.is_empty() || !app.derived.is_empty();
    for st in &app.states {
        let ident = kotlin_ident(&st.name);
        let ty = kotlin_type(&st.ty);
        let init_code = emit_expr_coerced(&st.init, &HashMap::new(), Some(&st.ty), &emit_ctx)?;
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
            CompileError::Internal(format!(
                "cyclic app derived state: {}",
                cycle.join(" -> ")
            ))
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
            let expr_code = emit_expr_coerced(&d.expr, &derived_env, Some(&d.ty), &emit_ctx)?;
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
    out.push_str("    fun clampToInt32(x: Double): Int {\n");
    out.push_str("        if (x.isNaN()) return 0\n");
    out.push_str("        if (x >= 2_147_483_647.0) return Int.MAX_VALUE\n");
    out.push_str("        if (x <= -2_147_483_648.0) return Int.MIN_VALUE\n");
    out.push_str("        return x.toInt()\n");
    out.push_str("    }\n\n");
    out.push_str("    fun floor(x: Double): Int = clampToInt32(kotlin.math.floor(x))\n\n");
    out.push_str("    fun ceil(x: Double): Int = clampToInt32(kotlin.math.ceil(x))\n\n");
    out.push_str("    fun round(x: Double): Int {\n");
    out.push_str("        if (x.isNaN()) return 0\n");
    out.push_str("        if (!x.isFinite()) return clampToInt32(x)\n");
    out.push_str("        val t = kotlin.math.truncate(x)\n");
    out.push_str("        val r = t + if (kotlin.math.abs(x - t) >= 0.5) kotlin.math.sign(x) else 0.0\n");
    out.push_str("        return clampToInt32(r)\n");
    out.push_str("    }\n\n");
    out.push_str("    fun sqrt(x: Double): Double {\n");
    out.push_str("        if (!x.isFinite() || x < 0.0) return 0.0\n");
    out.push_str("        val r = kotlin.math.sqrt(x)\n");
    out.push_str("        return if (r.isFinite()) r else 0.0\n");
    out.push_str("    }\n\n");
    out.push_str("    fun pow(base: Double, exp: Double): Double {\n");
    out.push_str("        val r = java.lang.Math.pow(base, exp)\n");
    out.push_str("        return if (r.isFinite()) r else 0.0\n");
    out.push_str("    }\n\n");
    out.push_str("    fun strLen(s: String): Int = s.codePointCount(0, s.length)\n\n");
    out.push_str("    fun substring(s: String, start: Int, end: Int): String {\n");
    out.push_str("        val n = s.codePointCount(0, s.length)\n");
    out.push_str("        val lo = start.coerceIn(0, n)\n");
    out.push_str("        val hi = end.coerceIn(lo, n)\n");
    out.push_str("        if (lo == hi) return \"\"\n");
    out.push_str("        val startIdx = s.offsetByCodePoints(0, lo)\n");
    out.push_str("        val endIdx = s.offsetByCodePoints(startIdx, hi - lo)\n");
    out.push_str("        return s.substring(startIdx, endIdx)\n");
    out.push_str("    }\n\n");
    out.push_str("    fun indexOf(s: String, needle: String): Int {\n");
    out.push_str("        if (needle.isEmpty()) return 0\n");
    out.push_str("        val utf16Idx = s.indexOf(needle)\n");
    out.push_str("        if (utf16Idx < 0) return -1\n");
    out.push_str("        return s.codePointCount(0, utf16Idx)\n");
    out.push_str("    }\n\n");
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
    let prev_pure = ctx.in_pure_fn.replace(true);
    let body = emit_expr_coerced(&func.body, &env, Some(&func.ret_ty), ctx);
    ctx.in_pure_fn.set(prev_pure);
    let body = body?;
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
    local_counter: Cell<usize>,
    in_pure_fn: Cell<bool>,
    shadowed_vars: RefCell<Vec<String>>,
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
            local_counter: Cell::new(0),
            in_pure_fn: Cell::new(false),
            shadowed_vars: RefCell::new(Vec::new()),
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

    fn next_local_id(&self) -> usize {
        let idx = self.local_counter.get();
        self.local_counter.set(idx + 1);
        idx
    }

    fn is_shadowed(&self, name: &str) -> bool {
        self.shadowed_vars.borrow().iter().any(|s| s == name)
    }

    fn push_shadow(&self, name: &str) {
        self.shadowed_vars.borrow_mut().push(name.to_string());
    }

    fn pop_shadow_to(&self, len: usize) {
        self.shadowed_vars.borrow_mut().truncate(len);
    }

    fn shadow_len(&self) -> usize {
        self.shadowed_vars.borrow().len()
    }
}

#[derive(Default)]
struct ScreenUsage {
    has_column: bool,
    has_row: bool,
    has_box: bool,
    has_lazy_column: bool,
    has_lazy_row: bool,
    has_lazy_items: bool,
    has_lazy_items_indexed: bool,
    has_basic_text: bool,
    has_text_field: bool,
    has_text_field_submit: bool,
    has_ime_action: bool,
    has_keyboard_type: bool,
    has_password_field: bool,
    has_switch: bool,
    has_switch_accent: bool,
    has_checkbox: bool,
    has_checkbox_accent: bool,
    has_slider: bool,
    has_slider_accent: bool,
    has_select: bool,
    has_date_picker: bool,
    has_date_picker_bounds: bool,
    has_date_picker_accent: bool,
    has_spinner: bool,
    has_progress: bool,
    has_segmented: bool,
    has_segmented_accent: bool,
    has_alert: bool,
    has_sheet: bool,
    has_dialog: bool,
    has_tabs_top: bool,
    has_tabs_bottom: bool,
    has_tabs_accent: bool,
    has_radio_group: bool,
    has_radio_group_accent: bool,
    has_disclosure: bool,
    has_circular_edge_border: bool,
    has_pull_refresh: bool,
    has_transition: bool,
    has_animated_visibility: bool,
    has_animated_content: bool,
    has_transition_color: bool,
    has_transition_float: bool,
    has_transition_dp: bool,
    has_transition_easing: bool,
    has_transition_fade: bool,
    has_transition_scale: bool,
    has_transition_slide_v: bool,
    has_transition_slide_h: bool,
    has_offset: bool,
    has_safe_drawing_padding: bool,
    has_window_insets_only: bool,
    has_layout_direction: bool,
    has_radial_gradient: bool,
    has_styled_border: bool,
    has_custom_shadow: bool,
    has_link: bool,
    has_image: bool,
    has_clickable: bool,
    has_combined_clickable: bool,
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
    has_size_modifier: bool,
    has_viewport: bool,
    has_graphics_layer: bool,
    has_blur: bool,
    has_gradient: bool,
    has_backdrop_blur: bool,
    has_edge_border: bool,
    has_text_decoration: bool,
    has_rich_text: bool,
    has_text_overflow: bool,
    has_z_index: bool,
    has_italic: bool,
    has_a11y_semantics: bool,
    has_a11y_label: bool,
    has_a11y_hidden: bool,
    has_a11y_heading: bool,
    has_a11y_role: bool,
    has_color_const: bool,
    has_hover_query: bool,
    has_press_query: bool,
    has_focus_query: bool,
    has_on_appear: bool,
    has_on_disappear: bool,
    has_on_change: bool,
    has_async_disappear: bool,
    used_icons: BTreeSet<&'static str>,
    used_vector_icons: BTreeSet<String>,
    tap_trigger_targets: HashSet<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SafeAreaMode {
    AllInsets,
    IgnoreAll,
    IgnoreTop,
    IgnoreBottom,
    IgnoreHorizontal,
    IgnoreVertical,
}

impl SafeAreaMode {
    fn from_node(node: &ViewNode) -> Self {
        match node.prop("ignores-safe-area").map(|p| &p.value) {
            Some(PropValue::Literal(LiteralValue::Bool(true))) => Self::IgnoreAll,
            Some(PropValue::Literal(LiteralValue::Bool(false))) => Self::AllInsets,
            Some(PropValue::Literal(LiteralValue::Keyword(kw))) => {
                match kw.trim().trim_start_matches(':').to_ascii_lowercase().as_str() {
                    "all" => Self::IgnoreAll,
                    "top" => Self::IgnoreTop,
                    "bottom" => Self::IgnoreBottom,
                    "horizontal" => Self::IgnoreHorizontal,
                    "vertical" => Self::IgnoreVertical,
                    _ => Self::AllInsets,
                }
            }
            _ => Self::AllInsets,
        }
    }
}

fn collect_root_safe_area_usage(node: &ViewNode, usage: &mut ScreenUsage) {
    if node.kind == ViewKind::If {
        for branch in &node.children {
            collect_root_safe_area_usage(branch, usage);
        }
        return;
    }
    match SafeAreaMode::from_node(node) {
        SafeAreaMode::AllInsets => usage.has_safe_drawing_padding = true,
        SafeAreaMode::IgnoreAll => {}
        SafeAreaMode::IgnoreTop
        | SafeAreaMode::IgnoreBottom
        | SafeAreaMode::IgnoreHorizontal
        | SafeAreaMode::IgnoreVertical => usage.has_window_insets_only = true,
    }
}

fn collect_tap_trigger_targets(node: &ViewNode, out: &mut HashSet<String>) {
    if let Some((event, target)) = node.animate_on()
        && event == "tap"
    {
        out.insert(target.to_string());
    }
    for child in &node.children {
        collect_tap_trigger_targets(child, out);
    }
}

fn if_transition_kind(node: &ViewNode) -> Option<&str> {
    if node.kind != ViewKind::If || node.children.is_empty() {
        return None;
    }
    match prop_keyword(node, "transition") {
        Some("fade") => Some("fade"),
        Some("scale") => Some("scale"),
        Some("slide-up") => Some("slide-up"),
        Some("slide-down") => Some("slide-down"),
        Some("slide-left") => Some("slide-left"),
        Some("slide-right") => Some("slide-right"),
        _ => None,
    }
}

fn if_transition_duration_ms(node: &ViewNode) -> i64 {
    match node.prop("duration").map(|p| &p.value) {
        Some(PropValue::Literal(LiteralValue::Int(i))) => (*i).max(1),
        Some(PropValue::Literal(LiteralValue::Float(f))) => (f.round() as i64).max(1),
        _ => 250,
    }
}

fn prop_layout_direction(node: &ViewNode) -> Option<&'static str> {
    match prop_keyword(node, "layout-direction") {
        Some("ltr") => Some("LayoutDirection.Ltr"),
        Some("rtl") => Some("LayoutDirection.Rtl"),
        _ => None,
    }
}

fn node_has_structured_shadow(node: &ViewNode) -> bool {
    [
        "shadow-color",
        "shadow-x",
        "shadow-y",
        "shadow-blur",
        "shadow-spread",
    ]
    .iter()
    .any(|p| node_has_prop_or_state(node, p))
}

fn node_has_state_override_or_expr(node: &ViewNode, prop_name: &str) -> bool {
    node.states.iter().any(|s| s.prop(prop_name).is_some())
        || matches!(node.prop(prop_name).map(|p| &p.value), Some(PropValue::Expr { .. }))
}

fn resolve_transition_easing_compose(node: &ViewNode) -> String {
    let default_curve = refinel_core::AnimationEasing::EaseOut.to_bezier();
    let curve = match node.prop("transition-easing").map(|p| &p.value) {
        Some(PropValue::Literal(LiteralValue::Keyword(kw))) => {
            refinel_core::AnimationEasing::from_keyword(kw)
                .map(|e| e.to_bezier())
                .unwrap_or(default_curve)
        }
        Some(PropValue::Literal(LiteralValue::Str(s))) => {
            refinel_core::AnimationEasing::from_keyword(s)
                .map(|e| e.to_bezier())
                .or_else(|| refinel_core::CubicBezier::parse(s).ok())
                .unwrap_or(default_curve)
        }
        _ => default_curve,
    };
    format!(
        "CubicBezierEasing({}f, {}f, {}f, {}f)",
        format_decimal(curve.x1, 4),
        format_decimal(curve.y1, 4),
        format_decimal(curve.x2, 4),
        format_decimal(curve.y2, 4),
    )
}

fn node_transition_duration_expr(
    node: &ViewNode,
    ctx: &EmitCtx<'_>,
    env: &HashMap<&str, ValueType>,
) -> Option<String> {
    let prop = node.prop("transition-duration")?;
    match &prop.value {
        PropValue::Literal(LiteralValue::Int(i)) if *i > 0 => Some(i.to_string()),
        PropValue::Literal(LiteralValue::Float(f)) if *f > 0.0 => {
            Some((f.round() as i64).max(1).to_string())
        }
        PropValue::Expr { expr, .. } => {
            emit_expr(expr, env, None, true, ctx)
                .ok()
                .map(|code| format!("({code}).toInt().coerceAtLeast(0)"))
        }
        _ => None,
    }
}

fn is_lowered_state_if_for(resolved: &ViewNode, styled: &ViewNode) -> bool {
    if resolved.kind != ViewKind::If {
        return false;
    }
    let Some(res_id) = resolved.id.as_deref() else {
        return false;
    };
    let Some((lhs, _)) = res_id.split_once("__state_if_") else {
        return false;
    };
    let styled_base = styled.id.as_deref().unwrap_or_else(|| styled.kind.as_str());
    refinel_core::strip_state_branch_suffix(lhs) == styled_base
}

fn find_first_state_leaf<'a>(node: &'a ViewNode, styled_base: &str) -> Option<&'a ViewNode> {
    if node.kind != ViewKind::If {
        let id = node.id.as_deref().unwrap_or_else(|| node.kind.as_str());
        if refinel_core::strip_state_branch_suffix(id) == styled_base {
            return Some(node);
        }
        return None;
    }
    for child in &node.children {
        if let Some(found) = find_first_state_leaf(child, styled_base) {
            return Some(found);
        }
    }
    None
}

fn is_compose_transition_interpolated_prop(name: &str) -> bool {
    matches!(
        name,
        "bg" | "color"
            | "opacity"
            | "scale"
            | "rotate"
            | "offset-x"
            | "offset-y"
            | "border-color"
            | "shadow-color"
            | "shadow-x"
            | "shadow-y"
            | "shadow-blur"
            | "shadow-spread"
            | "radius"
            | "radius-top"
            | "radius-bottom"
            | "radius-top-left"
            | "radius-top-right"
            | "radius-bottom-right"
            | "radius-bottom-left"
    )
}

fn state_props_are_all_interpolated(states: &[refinel_core::ViewStateOverride]) -> bool {
    states.iter().all(|s| {
        s.props.iter().all(|p| {
            is_compose_transition_interpolated_prop(&p.name)
                && !(p.name == "bg"
                    && matches!(
                        p.value,
                        PropValue::LinearGradient(_) | PropValue::RadialGradient(_)
                    ))
        })
    })
}

fn restore_transitioned_state_nodes(styled: &ViewNode, resolved: &ViewNode) -> ViewNode {
    let styled_base = styled.id.as_deref().unwrap_or_else(|| styled.kind.as_str());
    if !styled.states.is_empty()
        && node_has_active_transition(styled)
        && state_props_are_all_interpolated(&styled.states)
    {
        let lowered = is_lowered_state_if_for(resolved, styled);
        let direct_match = resolved
            .id
            .as_deref()
            .is_some_and(|id| refinel_core::strip_state_branch_suffix(id) == styled_base)
            && resolved.kind == styled.kind;
        let sample_leaf = if lowered {
            find_first_state_leaf(resolved, styled_base)
        } else if direct_match {
            Some(resolved)
        } else {
            None
        };
        if let Some(leaf) = sample_leaf {
            let mut out = styled.clone();
            if leaf.id.is_some() && !lowered {
                out.id = leaf.id.clone();
            }
            out.children = if leaf.children.len() == styled.children.len() {
                styled
                    .children
                    .iter()
                    .zip(&leaf.children)
                    .map(|(sc, rc)| restore_transitioned_state_nodes(sc, rc))
                    .collect()
            } else {
                leaf.children.clone()
            };
            return out;
        }
    }
    if !styled.states.is_empty() && is_lowered_state_if_for(resolved, styled) {
        let mut out = resolved.clone();
        out.children = resolved
            .children
            .iter()
            .map(|branch| restore_transitioned_state_nodes(styled, branch))
            .collect();
        return out;
    }
    let mut out = resolved.clone();
    if styled.children.len() == resolved.children.len() {
        out.children = styled
            .children
            .iter()
            .zip(&resolved.children)
            .map(|(sc, rc)| restore_transitioned_state_nodes(sc, rc))
            .collect();
    }
    out
}

fn node_has_active_transition(node: &ViewNode) -> bool {
    match node.prop("transition-duration").map(|p| &p.value) {
        Some(PropValue::Literal(LiteralValue::Int(i))) => *i > 0,
        Some(PropValue::Literal(LiteralValue::Float(f))) => *f > 0.0,
        Some(PropValue::Expr { .. }) => true,
        _ => false,
    }
}

fn wrap_animated_prop(
    fn_name: &str,
    target_expr: String,
    node: &ViewNode,
    ctx: &EmitCtx<'_>,
    env: &HashMap<&str, ValueType>,
    prop_name: &str,
) -> String {
    if !node_has_state_override_or_expr(node, prop_name) {
        return target_expr;
    }
    let Some(dur) = node_transition_duration_expr(node, ctx, env) else {
        return target_expr;
    };
    let easing = resolve_transition_easing_compose(node);
    let label = kotlin_string_literal(prop_name);
    format!(
        "{fn_name}(targetValue = {target_expr}, animationSpec = tween(durationMillis = {dur}, easing = {easing}), label = {label}).value"
    )
}

fn node_has_styled_border(node: &ViewNode) -> bool {
    let has_any_border = node_has_prop_or_state(node, "border")
        || [
            "border-top",
            "border-right",
            "border-bottom",
            "border-left",
        ]
        .iter()
        .any(|p| node_has_prop_or_state(node, p));
    has_any_border && matches!(prop_keyword(node, "border-style"), Some("dashed" | "dotted"))
}

fn collect_screen_overlays<'a>(
    node: &'a ViewNode,
    sheets: &mut Vec<&'a ViewNode>,
    dialogs: &mut Vec<&'a ViewNode>,
) {
    match node.kind {
        ViewKind::Sheet => {
            sheets.push(node);
            return;
        }
        ViewKind::Dialog => {
            dialogs.push(node);
            return;
        }
        _ => {}
    }
    for child in &node.children {
        collect_screen_overlays(child, sheets, dialogs);
    }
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

fn should_use_lazy_list(
    node: &ViewNode,
    ancestor_scroll_v: bool,
    ancestor_scroll_h: bool,
) -> Option<ViewKind> {
    if compose_container_wrap(node) {
        return None;
    }
    if node.children.iter().any(|c| if_transition_kind(c).is_some()) {
        return None;
    }
    let has_direct_for = node.children.iter().any(|c| c.kind == ViewKind::For);
    if !has_direct_for {
        return None;
    }
    match (effective_stack_kind(node), ScrollAxis::from_node(node)) {
        (ViewKind::VStack, ScrollAxis::Vertical) if !ancestor_scroll_v => Some(ViewKind::VStack),
        (ViewKind::HStack, ScrollAxis::Horizontal) if !ancestor_scroll_h => Some(ViewKind::HStack),
        _ => None,
    }
}

fn record_icon_usage(node: &ViewNode, usage: &mut ScreenUsage) {
    if let Some(icon_name) = prop_icon(node) {
        if let Some(mat) = compose_material_icon(icon_name) {
            usage.used_icons.insert(mat);
            usage.has_size_modifier = true;
        } else {
            let canonical = refinel_core::canonical_icon_name(icon_name).unwrap_or(icon_name);
            usage.used_vector_icons.insert(canonical.to_string());
        }
    }
}

fn collect_lazy_child_usage(
    child: &ViewNode,
    usage: &mut ScreenUsage,
    child_scroll_v: bool,
    child_scroll_h: bool,
) {
    match child.kind {
        ViewKind::Alert | ViewKind::Sheet | ViewKind::Dialog => {
            collect_usage(child, usage, child_scroll_v, child_scroll_h);
        }
        ViewKind::For => {
            if let Some(fl) = &child.for_loop {
                if fl.key.is_some() {
                    usage.has_lazy_items = true;
                } else {
                    usage.has_lazy_items_indexed = true;
                }
            }
            for body in &child.children {
                collect_usage(body, usage, child_scroll_v, child_scroll_h);
            }
        }
        ViewKind::If => {
            for branch in &child.children {
                collect_lazy_child_usage(branch, usage, child_scroll_v, child_scroll_h);
            }
        }
        _ => {
            collect_usage(child, usage, child_scroll_v, child_scroll_h);
        }
    }
}

fn collect_usage(
    node: &ViewNode,
    usage: &mut ScreenUsage,
    ancestor_scroll_v: bool,
    ancestor_scroll_h: bool,
) {
    if node_has_prop_or_state(node, "offset-x") || node_has_prop_or_state(node, "offset-y") {
        usage.has_offset = true;
    }
    if node_has_active_transition(node) {
        let is_bg_gradient = matches!(
            node.prop("bg").map(|p| &p.value),
            Some(PropValue::LinearGradient(_) | PropValue::RadialGradient(_))
        ) || node.states.iter().any(|s| {
            matches!(
                s.prop("bg").map(|p| &p.value),
                Some(PropValue::LinearGradient(_) | PropValue::RadialGradient(_))
            )
        });
        let color_props: &[&str] = if is_bg_gradient {
            &["color", "border-color", "shadow-color"]
        } else {
            &["bg", "color", "border-color", "shadow-color"]
        };
        if node.kind != ViewKind::Span && color_props.iter().any(|p| node_has_state_override_or_expr(node, p)) {
            usage.has_transition_color = true;
            usage.has_transition_easing = true;
        }
        if node.kind != ViewKind::Span
            && ["opacity", "scale", "rotate"]
                .iter()
                .any(|p| node_has_state_override_or_expr(node, p))
        {
            usage.has_transition_float = true;
            usage.has_transition_easing = true;
        }
        if node.kind != ViewKind::Span
            && [
                "offset-x",
                "offset-y",
                "radius",
                "radius-top",
                "radius-bottom",
                "radius-top-left",
                "radius-top-right",
                "radius-bottom-right",
                "radius-bottom-left",
                "shadow-x",
                "shadow-y",
                "shadow-blur",
                "shadow-spread",
            ]
            .iter()
            .any(|p| node_has_state_override_or_expr(node, p))
        {
            usage.has_transition_dp = true;
            usage.has_transition_easing = true;
        }
    }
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
        usage.has_color_const = true;
    }
    if node_has_prop_or_state(node, "bg") && node.prop("bg").is_none() {
        usage.has_color_const = true;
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
    if matches!(
        node.prop("bg").map(|p| &p.value),
        Some(PropValue::RadialGradient(_))
    ) || node.states.iter().any(|s| {
        matches!(
            s.prop("bg").map(|p| &p.value),
            Some(PropValue::RadialGradient(_))
        )
    }) {
        usage.has_radial_gradient = true;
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
        if node_has_any_radius(node) {
            usage.has_circular_edge_border = true;
        }
    }
    if node_has_styled_border(node) {
        usage.has_styled_border = true;
    }
    if prop_layout_direction(node).is_some() {
        usage.has_layout_direction = true;
    }
    if node.prop("on-refresh").is_some()
        && matches!(
            ScrollAxis::from_node(node),
            ScrollAxis::Vertical | ScrollAxis::Both
        )
    {
        usage.has_pull_refresh = true;
    }
    if node.prop("keyboard-type").is_some() {
        usage.has_keyboard_type = true;
    }
    if node_has_prop_or_state(node, "underline") || node_has_prop_or_state(node, "strikethrough") {
        usage.has_text_decoration = true;
    }
    if node_has_prop_or_state(node, "max-lines") {
        usage.has_text_overflow = true;
    }
    if node_has_prop_or_state(node, "z-index") {
        usage.has_z_index = true;
    }
    if node_has_prop_or_state(node, "italic") {
        usage.has_italic = true;
    }
    if node_has_prop_or_state(node, "a11y-label") {
        usage.has_a11y_semantics = true;
        usage.has_a11y_label = true;
    }
    if node_has_prop_or_state(node, "a11y-hidden") {
        usage.has_a11y_hidden = true;
    }
    if let Some(role) = prop_keyword(node, "a11y-role") {
        usage.has_a11y_semantics = true;
        match role {
            "header" => usage.has_a11y_heading = true,
            "button" | "image" => usage.has_a11y_role = true,
            _ => {}
        }
    }
    if node.prop("ime-action").is_some() {
        usage.has_ime_action = true;
    }

    let has_gestures = node.prop("on-long-press").is_some() || node.prop("on-double-tap").is_some();
    let is_tap_target = node
        .id
        .as_deref()
        .is_some_and(|id| usage.tap_trigger_targets.contains(id));
    let has_tap = node.prop("on-tap").is_some() || is_tap_target;
    let lazy_kind = should_use_lazy_list(node, ancestor_scroll_v, ancestor_scroll_h);

    match effective_stack_kind(node) {
        ViewKind::VStack => {
            if lazy_kind == Some(ViewKind::VStack) {
                usage.has_lazy_column = true;
            } else {
                usage.has_column = true;
            }
            if has_gestures {
                usage.has_combined_clickable = true;
            } else if has_tap {
                usage.has_clickable = true;
            }
        }
        ViewKind::HStack => {
            if lazy_kind == Some(ViewKind::HStack) {
                usage.has_lazy_row = true;
            } else if compose_container_wrap(node) {
                usage.has_flow_row = true;
            } else {
                usage.has_row = true;
            }
            if has_gestures {
                usage.has_combined_clickable = true;
            } else if has_tap {
                usage.has_clickable = true;
            }
        }
        ViewKind::Box | ViewKind::ZStack => {
            usage.has_box = true;
            if has_gestures {
                usage.has_combined_clickable = true;
            } else if has_tap {
                usage.has_clickable = true;
            }
        }
        ViewKind::Grid => {
            if has_gestures {
                usage.has_combined_clickable = true;
            } else if has_tap {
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
            if has_gestures {
                usage.has_combined_clickable = true;
            } else if has_tap {
                usage.has_clickable = true;
            }
            if prop_icon(node).is_some() {
                record_icon_usage(node, usage);
                usage.has_row = true;
                usage.has_box = true;
            }
        }
        ViewKind::Span => {
            usage.has_rich_text = true;
        }
        ViewKind::Button => {
            usage.has_box = true;
            usage.has_basic_text = true;
            usage.has_clickable = true;
            if prop_icon(node).is_some() {
                record_icon_usage(node, usage);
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
            if node.prop("align").is_some() {
                usage.has_text_align = true;
            }
            if node.prop("on-submit").is_some() {
                usage.has_text_field_submit = true;
            }
        }
        ViewKind::Image => {
            usage.has_image = true;
            if has_gestures {
                usage.has_combined_clickable = true;
            } else if has_tap {
                usage.has_clickable = true;
            }
        }
        ViewKind::Toggle => {
            usage.has_switch = true;
            if node_has_prop_or_state(node, "accent") {
                usage.has_switch_accent = true;
            }
            usage.has_row = true;
            usage.has_basic_text = true;
        }
        ViewKind::Checkbox => {
            usage.has_checkbox = true;
            if node_has_prop_or_state(node, "accent") {
                usage.has_checkbox_accent = true;
            }
            usage.has_row = true;
            usage.has_basic_text = true;
        }
        ViewKind::Slider => {
            usage.has_slider = true;
            if node_has_prop_or_state(node, "accent") {
                usage.has_slider_accent = true;
            }
        }
        ViewKind::Select => {
            usage.has_select = true;
            usage.has_box = true;
            usage.has_basic_text = true;
            usage.has_clickable = true;
            if node.prop("align").is_some() {
                usage.has_text_align = true;
            }
            if node.children.iter().any(|c| {
                c.kind == ViewKind::Option && (c.children.len() > 1 || (prop_icon(c).is_some() && c.prop("label").is_some()))
            }) {
                usage.has_row = true;
            }
        }
        ViewKind::DatePicker => {
            usage.has_date_picker = true;
            if node.prop("min").is_some() || node.prop("max").is_some() {
                usage.has_date_picker_bounds = true;
            }
            if node_has_prop_or_state(node, "accent") {
                usage.has_date_picker_accent = true;
            }
            usage.has_box = true;
            usage.has_basic_text = true;
            usage.has_clickable = true;
        }
        ViewKind::Spinner => {
            usage.has_spinner = true;
            if node_has_prop_or_state(node, "size") {
                usage.has_size_modifier = true;
            }
        }
        ViewKind::Divider => {
            usage.has_box = true;
        }
        ViewKind::Spacer => {
            usage.has_spacer = true;
        }
        ViewKind::Progress => {
            usage.has_progress = true;
        }
        ViewKind::Segmented => {
            usage.has_segmented = true;
            if node_has_prop_or_state(node, "accent")
                || node_has_prop_or_state(node, "color")
                || node.children.iter().any(|c| {
                    c.kind == ViewKind::Option
                        && (node_has_prop_or_state(c, "accent")
                            || node_has_prop_or_state(c, "color"))
                })
            {
                usage.has_segmented_accent = true;
            }
            if node.children.iter().any(|c| {
                c.kind == ViewKind::Option
                    && (c.children.len() > 1
                        || (prop_icon(c).is_some() && c.prop("label").is_some()))
            }) {
                usage.has_row = true;
            }
            usage.has_basic_text = true;
        }
        ViewKind::Stepper => {
            usage.has_row = true;
            usage.has_box = true;
            usage.has_basic_text = true;
            usage.has_clickable = true;
        }
        ViewKind::Alert => {
            usage.has_alert = true;
            usage.has_basic_text = true;
        }
        ViewKind::Sheet => {
            usage.has_sheet = true;
            usage.has_column = true;
        }
        ViewKind::Dialog => {
            usage.has_dialog = true;
            usage.has_column = true;
            if node.prop("width").is_none()
                || node
                    .prop("width")
                    .is_some_and(|p| p.is_fill() || p.percent().is_some())
            {
                usage.has_width_in = true;
            }
        }
        ViewKind::Tabs => {
            let is_bottom = prop_keyword(node, "position") == Some("bottom");
            if is_bottom {
                usage.has_tabs_bottom = true;
            } else {
                usage.has_tabs_top = true;
            }
            if node_has_prop_or_state(node, "accent")
                || node
                    .children
                    .iter()
                    .any(|c| c.kind == ViewKind::Tab && node_has_prop_or_state(c, "accent"))
            {
                usage.has_tabs_accent = true;
            }
            usage.has_column = true;
            usage.has_box = true;
            usage.has_basic_text = true;
        }
        ViewKind::Tab | ViewKind::Option | ViewKind::DisclosureHeader => {
            if let Some(icon_name) = prop_icon(node) {
                let canonical = refinel_core::canonical_icon_name(icon_name).unwrap_or(icon_name);
                usage.used_vector_icons.insert(canonical.to_string());
            }
            if node.kind == ViewKind::Option && node.prop("label").is_some() {
                usage.has_basic_text = true;
            }
        }
        ViewKind::RadioGroup => {
            usage.has_radio_group = true;
            if node_has_prop_or_state(node, "accent")
                || node
                    .children
                    .iter()
                    .any(|c| c.kind == ViewKind::Option && node_has_prop_or_state(c, "accent"))
            {
                usage.has_radio_group_accent = true;
            }
            if prop_keyword(node, "direction") != Some("horizontal") {
                usage.has_column = true;
            }
            usage.has_row = true;
            usage.has_basic_text = true;
        }
        ViewKind::Disclosure => {
            usage.has_disclosure = true;
            usage.has_column = true;
            usage.has_row = true;
            usage.has_basic_text = true;
            usage.has_clickable = true;
            usage.has_height_in = true;
            if let Some(icon_name) = prop_icon(node) {
                let canonical = refinel_core::canonical_icon_name(icon_name).unwrap_or(icon_name);
                usage.used_vector_icons.insert(canonical.to_string());
            }
        }
        ViewKind::Link => {
            usage.has_link = true;
            usage.has_clickable = true;
            usage.has_basic_text = true;
            if !node.children.is_empty() {
                usage.has_row = true;
            } else if prop_icon(node).is_some() {
                record_icon_usage(node, usage);
                usage.has_row = true;
                usage.has_box = true;
            }
        }
        ViewKind::If => {
            usage.has_if = true;
            if let Some(tr) = if_transition_kind(node) {
                usage.has_transition = true;
                if node.children.len() >= 2 {
                    usage.has_animated_content = true;
                } else {
                    usage.has_animated_visibility = true;
                }
                match tr {
                    "fade" => usage.has_transition_fade = true,
                    "scale" => {
                        usage.has_transition_scale = true;
                        usage.has_transition_fade = true;
                    }
                    "slide-up" | "slide-down" => {
                        usage.has_transition_slide_v = true;
                        usage.has_transition_fade = true;
                    }
                    "slide-left" | "slide-right" => {
                        usage.has_transition_slide_h = true;
                        usage.has_transition_fade = true;
                    }
                    _ => {}
                }
            }
        }
        ViewKind::For => usage.has_for = true,
        ViewKind::Icon => {
            usage.has_box = true;
            usage.has_color_const = true;
            if has_gestures {
                usage.has_combined_clickable = true;
            } else if has_tap {
                usage.has_clickable = true;
            }
            if let Some(icon_name) = prop_icon(node) {
                let canonical = refinel_core::canonical_icon_name(icon_name).unwrap_or(icon_name);
                usage.used_vector_icons.insert(canonical.to_string());
            }
            for st in &node.states {
                if let Some(PropValue::IconRef { name, .. }) = st.prop("icon").map(|p| &p.value) {
                    let canonical = refinel_core::canonical_icon_name(name).unwrap_or(name);
                    usage.used_vector_icons.insert(canonical.to_string());
                }
            }
        }
    }

    let scroll_axis = ScrollAxis::from_node(node);
    if lazy_kind.is_none() {
        match scroll_axis {
            ScrollAxis::Vertical => usage.has_v_scroll = true,
            ScrollAxis::Horizontal => usage.has_h_scroll = true,
            ScrollAxis::Both => {
                usage.has_v_scroll = true;
                usage.has_h_scroll = true;
            }
            ScrollAxis::None => {}
        }
    }
    if let Some(font_prop) = node.prop("font")
        && matches!(font_prop.value, PropValue::Literal(LiteralValue::Str(_)))
    {
        usage.has_custom_font = true;
    }
    if node_has_structured_shadow(node) {
        usage.has_custom_shadow = true;
        usage.has_color_const = true;
    } else if node.prop("shadow").is_some() {
        usage.has_shadow = true;
        usage.has_color_const = true;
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

    let child_scroll_v =
        ancestor_scroll_v || matches!(scroll_axis, ScrollAxis::Vertical | ScrollAxis::Both);
    let child_scroll_h =
        ancestor_scroll_h || matches!(scroll_axis, ScrollAxis::Horizontal | ScrollAxis::Both);

    if lazy_kind.is_some() {
        for child in &node.children {
            collect_lazy_child_usage(child, usage, child_scroll_v, child_scroll_h);
        }
    } else {
        for child in &node.children {
            collect_usage(child, usage, child_scroll_v, child_scroll_h);
        }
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
    for d in &app.derived {
        state_types.insert(d.name.as_str(), d.ty.clone());
    }
    for param in &screen.params {
        state_types.insert(param.name.as_str(), param.ty.clone());
    }
    for st in &screen.states {
        state_types.insert(st.name.as_str(), st.ty.clone());
    }
    for d in &screen.derived {
        state_types.insert(d.name.as_str(), d.ty.clone());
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
    collect_tap_trigger_targets(&screen.view, &mut usage.tap_trigger_targets);
    collect_root_safe_area_usage(&screen.view, &mut usage);
    collect_usage(&screen.view, &mut usage, false, false);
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

    out.push('\n');
    let mut opt_ins = Vec::new();
    if usage.has_date_picker || usage.has_sheet || usage.has_pull_refresh {
        opt_ins.push("ExperimentalMaterial3Api::class");
    }
    if usage.has_combined_clickable {
        opt_ins.push("ExperimentalFoundationApi::class");
    }
    if !opt_ins.is_empty() {
        let _ = writeln!(out, "@OptIn({})", opt_ins.join(", "));
    }
    out.push_str("@Composable\n");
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
    if usage.has_link {
        out.push_str("    val __uriHandler = LocalUriHandler.current\n");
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
    for d in &app.derived {
        init_env.insert(d.name.as_str(), d.ty.clone());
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

    if !screen.derived.is_empty() {
        let order = topo_sort_deriveds(&screen.derived).map_err(|cycle| {
            CompileError::Internal(format!(
                "cyclic screen derived state in '{}': {}",
                screen.name,
                cycle.join(" -> ")
            ))
        })?;
        for idx in order {
            let d = &screen.derived[idx];
            let raw_ident = kotlin_raw_ident(&d.name);
            let ty = kotlin_type(&d.ty);
            let expr_code = emit_expr_coerced(&d.expr, &ctx.state_types, Some(&d.ty), &ctx.emit)?;
            let _ = writeln!(out, "    fun __derived_{raw_ident}(): {ty} = {expr_code}");
        }
    }

    if usage.has_capabilities
        || usage.has_link
        || usage.has_async_action
        || !screen.states.is_empty()
        || !screen.derived.is_empty()
        || (use_app_store && !app.states.is_empty())
        || usage.has_animation_trigger
        || usage.has_hover_query
        || usage.has_press_query
        || usage.has_focus_query
    {
        out.push('\n');
    }

    let mut hoisted_sheets = Vec::new();
    let mut hoisted_dialogs = Vec::new();
    collect_screen_overlays(&screen.view, &mut hoisted_sheets, &mut hoisted_dialogs);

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
            false,
            false,
        )?;
        for sheet_node in &hoisted_sheets {
            emit_sheet_node(&mut out, &ctx, sheet_node, &ctx.state_types, 2)?;
        }
        for dialog_node in &hoisted_dialogs {
            emit_dialog_node(&mut out, &ctx, dialog_node, &ctx.state_types, 2)?;
        }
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
            false,
            false,
        )?;
        for sheet_node in &hoisted_sheets {
            emit_sheet_node(&mut out, &ctx, sheet_node, &ctx.state_types, 1)?;
        }
        for dialog_node in &hoisted_dialogs {
            emit_dialog_node(&mut out, &ctx, dialog_node, &ctx.state_types, 1)?;
        }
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
    if usage.has_animated_content {
        out.push_str("import androidx.compose.animation.AnimatedContent\n");
    }
    if usage.has_animated_visibility || usage.has_disclosure {
        out.push_str("import androidx.compose.animation.AnimatedVisibility\n");
    }
    if usage.has_transition_color {
        out.push_str("import androidx.compose.animation.animateColorAsState\n");
    }
    if usage.has_transition || usage.has_disclosure || usage.has_transition_easing {
        out.push_str("import androidx.compose.animation.core.CubicBezierEasing\n");
    }
    if usage.has_transition_dp {
        out.push_str("import androidx.compose.animation.core.animateDpAsState\n");
    }
    if usage.has_transition_float {
        out.push_str("import androidx.compose.animation.core.animateFloatAsState\n");
    }
    if usage.has_transition || usage.has_disclosure || usage.has_transition_easing {
        out.push_str("import androidx.compose.animation.core.tween\n");
    }
    if usage.has_disclosure {
        out.push_str("import androidx.compose.animation.expandVertically\n");
    }
    if usage.has_transition_fade || usage.has_disclosure {
        out.push_str("import androidx.compose.animation.fadeIn\n");
        out.push_str("import androidx.compose.animation.fadeOut\n");
    }
    if usage.has_transition_scale {
        out.push_str("import androidx.compose.animation.scaleIn\n");
        out.push_str("import androidx.compose.animation.scaleOut\n");
    }
    if usage.has_disclosure {
        out.push_str("import androidx.compose.animation.shrinkVertically\n");
    }
    if usage.has_transition_slide_h {
        out.push_str("import androidx.compose.animation.slideInHorizontally\n");
        out.push_str("import androidx.compose.animation.slideOutHorizontally\n");
    }
    if usage.has_transition_slide_v {
        out.push_str("import androidx.compose.animation.slideInVertically\n");
        out.push_str("import androidx.compose.animation.slideOutVertically\n");
    }
    if usage.has_animated_content {
        out.push_str("import androidx.compose.animation.togetherWith\n");
    }
    if usage.has_combined_clickable {
        out.push_str("import androidx.compose.foundation.ExperimentalFoundationApi\n");
    }
    out.push_str("import androidx.compose.foundation.background\n");
    out.push_str("import androidx.compose.foundation.border\n");
    if usage.has_clickable {
        out.push_str("import androidx.compose.foundation.clickable\n");
    }
    if usage.has_combined_clickable {
        out.push_str("import androidx.compose.foundation.combinedClickable\n");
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
    if usage.has_column
        || usage.has_row
        || usage.has_flow_row
        || usage.has_lazy_column
        || usage.has_lazy_row
    {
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
    if usage.has_window_insets_only {
        out.push_str("import androidx.compose.foundation.layout.WindowInsets\n");
        out.push_str("import androidx.compose.foundation.layout.WindowInsetsSides\n");
    }
    out.push_str("import androidx.compose.foundation.layout.fillMaxHeight\n");
    out.push_str("import androidx.compose.foundation.layout.fillMaxSize\n");
    out.push_str("import androidx.compose.foundation.layout.fillMaxWidth\n");
    out.push_str("import androidx.compose.foundation.layout.height\n");
    if usage.has_offset {
        out.push_str("import androidx.compose.foundation.layout.offset\n");
    }
    if usage.has_window_insets_only {
        out.push_str("import androidx.compose.foundation.layout.only\n");
    }
    out.push_str("import androidx.compose.foundation.layout.padding\n");
    if usage.has_window_insets_only {
        out.push_str("import androidx.compose.foundation.layout.safeDrawing\n");
    }
    if usage.has_safe_drawing_padding {
        out.push_str("import androidx.compose.foundation.layout.safeDrawingPadding\n");
    }
    if usage.has_size_modifier || !usage.used_icons.is_empty() {
        out.push_str("import androidx.compose.foundation.layout.size\n");
    }
    out.push_str("import androidx.compose.foundation.layout.width\n");
    if usage.has_window_insets_only {
        out.push_str("import androidx.compose.foundation.layout.windowInsetsPadding\n");
    }
    if usage.has_width_in {
        out.push_str("import androidx.compose.foundation.layout.widthIn\n");
    }
    if usage.has_height_in {
        out.push_str("import androidx.compose.foundation.layout.heightIn\n");
    }
    if usage.has_aspect_ratio {
        out.push_str("import androidx.compose.foundation.layout.aspectRatio\n");
    }
    if usage.has_lazy_column {
        out.push_str("import androidx.compose.foundation.lazy.LazyColumn\n");
    }
    if usage.has_lazy_row {
        out.push_str("import androidx.compose.foundation.lazy.LazyRow\n");
    }
    if usage.has_lazy_items {
        out.push_str("import androidx.compose.foundation.lazy.items\n");
    }
    if usage.has_lazy_items_indexed {
        out.push_str("import androidx.compose.foundation.lazy.itemsIndexed\n");
    }
    if usage.has_width_in || usage.has_height_in {
        out.push_str("import androidx.compose.ui.unit.Dp\n");
    }
    if usage.has_radio_group {
        out.push_str("import androidx.compose.foundation.selection.selectable\n");
        out.push_str("import androidx.compose.foundation.selection.selectableGroup\n");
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
    }
    if usage.has_text_field_submit || usage.has_ime_action || usage.has_keyboard_type {
        out.push_str("import androidx.compose.foundation.text.KeyboardOptions\n");
    }
    if usage.has_password_field {
        out.push_str("import androidx.compose.ui.text.input.PasswordVisualTransformation\n");
    }
    if usage.has_alert {
        out.push_str("import androidx.compose.material3.AlertDialog\n");
    }
    if usage.has_checkbox {
        out.push_str("import androidx.compose.material3.Checkbox\n");
        if usage.has_checkbox_accent {
            out.push_str("import androidx.compose.material3.CheckboxDefaults\n");
        }
    }
    if usage.has_spinner {
        out.push_str("import androidx.compose.material3.CircularProgressIndicator\n");
    }
    if usage.has_date_picker {
        out.push_str("import androidx.compose.material3.DatePicker\n");
        if usage.has_date_picker_accent {
            out.push_str("import androidx.compose.material3.DatePickerDefaults\n");
        }
        out.push_str("import androidx.compose.material3.DatePickerDialog\n");
        if usage.has_date_picker_bounds {
            out.push_str("import androidx.compose.material3.SelectableDates\n");
        }
        out.push_str("import androidx.compose.material3.rememberDatePickerState\n");
    }
    if usage.has_date_picker || usage.has_sheet || usage.has_pull_refresh {
        out.push_str("import androidx.compose.material3.ExperimentalMaterial3Api\n");
    }
    if usage.has_sheet {
        out.push_str("import androidx.compose.material3.ModalBottomSheet\n");
        out.push_str("import androidx.compose.material3.rememberModalBottomSheetState\n");
    }
    if usage.has_pull_refresh {
        out.push_str("import androidx.compose.material3.pulltorefresh.PullToRefreshBox\n");
    }
    if usage.has_select {
        out.push_str("import androidx.compose.material3.DropdownMenu\n");
        out.push_str("import androidx.compose.material3.DropdownMenuItem\n");
    }
    if usage.has_progress {
        out.push_str("import androidx.compose.material3.LinearProgressIndicator\n");
    }
    if usage.has_tabs_bottom {
        out.push_str("import androidx.compose.material3.NavigationBar\n");
        out.push_str("import androidx.compose.material3.NavigationBarItem\n");
        if usage.has_tabs_accent {
            out.push_str("import androidx.compose.material3.NavigationBarItemDefaults\n");
        }
    }
    if usage.has_radio_group {
        out.push_str("import androidx.compose.material3.RadioButton\n");
        if usage.has_radio_group_accent {
            out.push_str("import androidx.compose.material3.RadioButtonDefaults\n");
        }
    }
    if usage.has_segmented {
        out.push_str("import androidx.compose.material3.SegmentedButton\n");
        out.push_str("import androidx.compose.material3.SegmentedButtonDefaults\n");
        out.push_str("import androidx.compose.material3.SingleChoiceSegmentedButtonRow\n");
    }
    if usage.has_tabs_top {
        out.push_str("import androidx.compose.material3.Tab\n");
        out.push_str("import androidx.compose.material3.TabRow\n");
        if usage.has_tabs_accent {
            out.push_str("import androidx.compose.material3.TabRowDefaults\n");
            out.push_str("import androidx.compose.material3.TabRowDefaults.tabIndicatorOffset\n");
        }
    }
    if usage.has_slider {
        out.push_str("import androidx.compose.material3.Slider\n");
        if usage.has_slider_accent {
            out.push_str("import androidx.compose.material3.SliderDefaults\n");
        }
    }
    if usage.has_switch {
        out.push_str("import androidx.compose.material3.Switch\n");
        if usage.has_switch_accent {
            out.push_str("import androidx.compose.material3.SwitchDefaults\n");
        }
    }
    if usage.has_alert || usage.has_date_picker {
        out.push_str("import androidx.compose.material3.TextButton\n");
    }
    if !usage.used_icons.is_empty() {
        out.push_str("import androidx.compose.material.icons.Icons\n");
        for icon in &usage.used_icons {
            let _ = writeln!(out, "import androidx.compose.material.icons.rounded.{icon}");
        }
        out.push_str("import androidx.compose.material3.Icon\n");
    }
    out.push_str("import androidx.compose.runtime.Composable\n");
    if usage.has_layout_direction {
        out.push_str("import androidx.compose.runtime.CompositionLocalProvider\n");
    }
    if usage.has_on_disappear {
        out.push_str("import androidx.compose.runtime.DisposableEffect\n");
    }
    if usage.has_on_appear || usage.has_on_change {
        out.push_str("import androidx.compose.runtime.LaunchedEffect\n");
    }
    let uses_state_delegates = !screen.states.is_empty()
        || (use_app_store && !app.states.is_empty())
        || usage.has_focus_query
        || usage.has_on_change
        || usage.has_select
        || usage.has_date_picker
        || usage.has_pull_refresh;
    if uses_state_delegates {
        out.push_str("import androidx.compose.runtime.getValue\n");
    }
    if usage.has_if || usage.has_for {
        out.push_str("import androidx.compose.runtime.key\n");
    }
    let needs_mutable_state = !screen.states.is_empty()
        || usage.has_focus_query
        || usage.has_on_change
        || usage.has_select
        || usage.has_date_picker
        || usage.has_pull_refresh;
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
    if usage.has_gradient || usage.has_radial_gradient {
        out.push_str("import androidx.compose.ui.draw.drawBehind\n");
    }
    if usage.has_edge_border || usage.has_styled_border {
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
    if usage.has_styled_border || usage.has_circular_edge_border {
        out.push_str("import androidx.compose.ui.geometry.Size\n");
    }
    if usage.has_gradient || usage.has_radial_gradient {
        out.push_str("import androidx.compose.ui.graphics.Brush\n");
        if !usage.has_styled_border {
            out.push_str("import androidx.compose.ui.graphics.drawOutline\n");
        }
    }
    if usage.has_color_const || usage.has_shadow || usage.has_custom_shadow || usage.has_backdrop_blur {
        out.push_str("import androidx.compose.ui.graphics.Color\n");
    }
    if usage.has_styled_border {
        out.push_str("import androidx.compose.ui.graphics.PathEffect\n");
        out.push_str("import androidx.compose.ui.graphics.StrokeCap\n");
        out.push_str("import androidx.compose.ui.graphics.drawOutline\n");
        out.push_str("import androidx.compose.ui.graphics.drawscope.Stroke\n");
        out.push_str("import androidx.compose.ui.graphics.drawscope.translate\n");
    } else if usage.has_circular_edge_border {
        out.push_str("import androidx.compose.ui.graphics.StrokeCap\n");
        out.push_str("import androidx.compose.ui.graphics.drawscope.Stroke\n");
    }
    if usage.has_graphics_layer {
        out.push_str("import androidx.compose.ui.graphics.graphicsLayer\n");
    }
    if usage.has_hover_query || usage.has_press_query {
        out.push_str("import androidx.compose.ui.input.pointer.PointerEventType\n");
        out.push_str("import androidx.compose.ui.input.pointer.pointerInput\n");
    }
    if usage.has_image {
        out.push_str("import androidx.compose.ui.layout.ContentScale\n");
    }
    if usage.has_capabilities {
        out.push_str("import androidx.compose.ui.platform.LocalContext\n");
    }
    if usage.has_layout_direction || usage.has_transition_slide_h {
        out.push_str("import androidx.compose.ui.platform.LocalLayoutDirection\n");
    }
    if usage.has_link {
        out.push_str("import androidx.compose.ui.platform.LocalUriHandler\n");
    }
    out.push_str("import androidx.compose.ui.platform.testTag\n");
    if usage.has_a11y_role || usage.has_radio_group {
        out.push_str("import androidx.compose.ui.semantics.Role\n");
    }
    if usage.has_a11y_hidden {
        out.push_str("import androidx.compose.ui.semantics.clearAndSetSemantics\n");
    }
    if usage.has_a11y_label {
        out.push_str("import androidx.compose.ui.semantics.contentDescription\n");
    }
    if usage.has_a11y_heading {
        out.push_str("import androidx.compose.ui.semantics.heading\n");
    }
    if usage.has_a11y_role {
        out.push_str("import androidx.compose.ui.semantics.role\n");
    }
    if usage.has_a11y_semantics {
        out.push_str("import androidx.compose.ui.semantics.semantics\n");
    }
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
    if usage.has_italic {
        out.push_str("import androidx.compose.ui.text.font.FontStyle\n");
    }
    if usage.has_text_field_submit || usage.has_ime_action {
        out.push_str("import androidx.compose.ui.text.input.ImeAction\n");
    }
    if usage.has_keyboard_type {
        out.push_str("import androidx.compose.ui.text.input.KeyboardType\n");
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
    if usage.has_layout_direction || usage.has_transition_slide_h {
        out.push_str("import androidx.compose.ui.unit.LayoutDirection\n");
    }
    out.push_str("import androidx.compose.ui.unit.dp\n");
    if usage.has_basic_text || usage.has_text_field {
        out.push_str("import androidx.compose.ui.unit.sp\n");
    }
    if usage.has_dialog {
        out.push_str("import androidx.compose.ui.window.Dialog\n");
    }
    if usage.has_alert || usage.has_dialog {
        out.push_str("import androidx.compose.ui.window.DialogProperties\n");
    }
    if usage.has_z_index {
        out.push_str("import androidx.compose.ui.zIndex\n");
    }
    if usage.has_date_picker {
        out.push_str("import java.time.Instant\n");
        out.push_str("import java.time.LocalDate\n");
        out.push_str("import java.time.ZoneOffset\n");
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

fn build_compose_action_prop(
    ctx: &ScreenCtx<'_>,
    node: &ViewNode,
    prop_name: &str,
    env: &HashMap<&str, ValueType>,
) -> Result<Option<String>, CompileError> {
    let Some(prop) = node.prop(prop_name) else {
        return Ok(None);
    };
    let PropValue::ActionCall { name, args } = &prop.value else {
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

fn build_compose_on_change_body(
    ctx: &ScreenCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    node_id: &str,
) -> Result<Option<String>, CompileError> {
    let mut parts = Vec::new();
    if let Some(call) = build_compose_action_prop(ctx, node, "on-change", env)? {
        parts.push(call);
    }
    let change_targets = ctx
        .emit
        .screen
        .map(|screen| {
            refinel_core::collect_animation_trigger_targets(&screen.view, "change", node_id)
        })
        .unwrap_or_default();
    for target in change_targets {
        parts.push(compose_animation_trigger_tick(&target));
    }
    if parts.is_empty() {
        Ok(None)
    } else {
        Ok(Some(parts.join("; ")))
    }
}

fn compose_ime_action(kw: Option<&str>) -> (&'static str, &'static str) {
    match kw {
        Some("default") => ("ImeAction.Default", "onDone"),
        Some("done") => ("ImeAction.Done", "onDone"),
        Some("go") => ("ImeAction.Go", "onGo"),
        Some("next") => ("ImeAction.Next", "onNext"),
        Some("search") => ("ImeAction.Search", "onSearch"),
        Some("send") => ("ImeAction.Send", "onSend"),
        _ => ("ImeAction.Done", "onDone"),
    }
}

fn build_compose_submit_body(
    ctx: &ScreenCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    node_id: &str,
) -> Result<Option<String>, CompileError> {
    let mut submit_parts = Vec::new();
    if let Some(call) = build_compose_action_prop(ctx, node, "on-submit", env)? {
        submit_parts.push(call);
    }
    let submit_targets = ctx
        .emit
        .screen
        .map(|screen| {
            refinel_core::collect_animation_trigger_targets(&screen.view, "submit", node_id)
        })
        .unwrap_or_default();
    for target in submit_targets {
        submit_parts.push(compose_animation_trigger_tick(&target));
    }
    if submit_parts.is_empty() {
        Ok(None)
    } else {
        Ok(Some(submit_parts.join("; ")))
    }
}

fn build_compose_raw_action_call(
    ctx: &ScreenCtx<'_>,
    node: &ViewNode,
    prop_name: &str,
    env: &HashMap<&str, ValueType>,
) -> Result<Option<(String, bool)>, CompileError> {
    let Some(prop) = node.prop(prop_name) else {
        return Ok(None);
    };
    let PropValue::ActionCall { name, args } = &prop.value else {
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
    Ok(Some((format!("{fn_name}({})", call_args.join(", ")), is_async)))
}

fn compose_keyboard_type(kw: Option<&str>) -> Option<&'static str> {
    match kw {
        Some("default") => Some("KeyboardType.Text"),
        Some("email") => Some("KeyboardType.Email"),
        Some("number") => Some("KeyboardType.Number"),
        Some("decimal") => Some("KeyboardType.Decimal"),
        Some("phone") => Some("KeyboardType.Phone"),
        Some("url") => Some("KeyboardType.Uri"),
        _ => None,
    }
}

fn emit_max_length_expr(
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
) -> Result<Option<String>, CompileError> {
    let Some(p) = node.prop("max-length") else {
        return Ok(None);
    };
    match &p.value {
        PropValue::Literal(LiteralValue::Int(i)) => Ok(Some((*i).max(0).to_string())),
        PropValue::Expr { expr, .. } => {
            let code = emit_expr_coerced(expr, env, Some(&ValueType::Int), ctx)?;
            Ok(Some(format!("({code}).toInt().coerceAtLeast(0)")))
        }
        _ => Ok(None),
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

    let shadow_len = ctx.shadow_len();
    let mut env = state_types.clone();
    let mut params_kt = Vec::with_capacity(action.params.len());
    for param in &action.params {
        let p_ident = kotlin_ident(&param.name);
        let p_ty = param.ty.clone().unwrap_or(ValueType::String);
        params_kt.push(format!("{p_ident}: {}", kotlin_type(&p_ty)));
        env.insert(param.name.as_str(), p_ty);
        ctx.push_shadow(&param.name);
    }

    let prefix = if is_async { "suspend fun" } else { "fun" };
    let _ = writeln!(out, "    {prefix} {fn_name}({}) {{", params_kt.join(", "));
    let res = emit_stmt(out, &action.body, state_types, &env, ctx, &fn_name, 2);
    ctx.pop_shadow_to(shadow_len);
    res?;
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
            let shadow_len = ctx.shadow_len();
            let mut local_env = env.clone();
            let _ = writeln!(out, "{pad}run {{");
            for b in bindings {
                let b_ty = infer_expr_type(ctx.app, ctx.screen, &b.value, &local_env, None);
                let b_code = emit_expr(&b.value, &local_env, b_ty.as_ref(), true, ctx)?;
                let _ = writeln!(out, "{pad}    val {} = {b_code}", kotlin_ident(&b.name));
                if let Some(ty) = b_ty {
                    local_env.insert(b.name.as_str(), ty);
                }
                ctx.push_shadow(&b.name);
            }
            let res = emit_stmt(
                out,
                body,
                state_types,
                &local_env,
                ctx,
                action_fn_name,
                indent + 1,
            );
            ctx.pop_shadow_to(shadow_len);
            res?;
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
                let shadow_len = ctx.shadow_len();
                let mut arm_env = env.clone();
                let (cond_pat, binding_line, bound_name) = emit_kotlin_pattern(
                    &arm.pattern,
                    scrut_ty.as_ref(),
                    &mvar,
                    &mut arm_env,
                    ctx.app,
                );
                if let Some(bn) = bound_name {
                    ctx.push_shadow(bn);
                }
                let _ = writeln!(out, "{pad}    {cond_pat} -> {{");
                if let Some(bind) = binding_line {
                    let _ = writeln!(out, "{pad}        {bind}");
                }
                let res = emit_stmt(
                    out,
                    &arm.body,
                    state_types,
                    &arm_env,
                    ctx,
                    action_fn_name,
                    indent + 2,
                );
                ctx.pop_shadow_to(shadow_len);
                res?;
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
    ancestor_scroll_v: bool,
    ancestor_scroll_h: bool,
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
                    ancestor_scroll_v,
                    ancestor_scroll_h,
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
        ancestor_scroll_v,
        ancestor_scroll_h,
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
    ancestor_scroll_v: bool,
    ancestor_scroll_h: bool,
) -> Result<(), CompileError> {
    let pad = "    ".repeat(indent);
    let node_id = node.id.as_deref().unwrap_or("");
    let test_tag = emit_test_tag_expr(node_id, key_suffix);
    let prev_tag = ctx.emit.current_tag_expr.replace(Some(test_tag.clone()));
    let prev_suffix = ctx
        .emit
        .current_key_suffix
        .replace(key_suffix.map(ToOwned::to_owned));
    let layout_dir = if matches!(node.kind, ViewKind::Sheet | ViewKind::Dialog) {
        None
    } else {
        prop_layout_direction(node)
    };
    let result = if let Some(ld) = layout_dir {
        let _ = writeln!(
            out,
            "{pad}CompositionLocalProvider(LocalLayoutDirection provides {ld}) {{"
        );
        let inner_pad = "    ".repeat(indent + 1);
        let res = emit_view_node_body(
            out,
            ctx,
            node,
            env,
            key_suffix,
            indent + 1,
            is_root,
            parent_stack,
            ancestor_scroll_v,
            ancestor_scroll_h,
            &inner_pad,
            node_id,
            &test_tag,
        );
        let _ = writeln!(out, "{pad}}}");
        res
    } else {
        emit_view_node_body(
            out,
            ctx,
            node,
            env,
            key_suffix,
            indent,
            is_root,
            parent_stack,
            ancestor_scroll_v,
            ancestor_scroll_h,
            &pad,
            node_id,
            &test_tag,
        )
    };
    ctx.emit.current_tag_expr.replace(prev_tag);
    ctx.emit.current_key_suffix.replace(prev_suffix);
    result
}

fn emit_alert_node(
    out: &mut String,
    ctx: &ScreenCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    key_suffix: Option<&str>,
    indent: usize,
) -> Result<(), CompileError> {
    let pad = "    ".repeat(indent);
    let node_id = node.id.as_deref().unwrap_or("");
    let test_tag = emit_test_tag_expr(node_id, key_suffix);
    let bind_prop = node
        .prop("bind")
        .ok_or_else(|| CompileError::Internal("alert node missing :bind".to_string()))?;
    let state_ident = match &bind_prop.value {
        PropValue::StateBind { name } => kotlin_ident(name),
        _ => {
            return Err(CompileError::Internal(
                "alert :bind must be a state binding".to_string(),
            ));
        }
    };
    let title_prop = node
        .prop("title")
        .ok_or_else(|| CompileError::Internal("alert node missing :title".to_string()))?;
    let title_expr = emit_string_prop(&ctx.emit, &title_prop.value, env)?;
    let message_expr = match node.prop("message") {
        Some(p) => Some(emit_string_prop(&ctx.emit, &p.value, env)?),
        None => None,
    };
    let confirm_label = match node.prop("confirm-label") {
        Some(p) => emit_string_prop(&ctx.emit, &p.value, env)?,
        None => "\"OK\"".to_string(),
    };
    let cancel_label = match node.prop("cancel-label") {
        Some(p) => Some(emit_string_prop(&ctx.emit, &p.value, env)?),
        None => None,
    };
    let has_cancel = cancel_label.is_some();
    let on_confirm_call = build_compose_action_prop(ctx, node, "on-confirm", env)?;
    let on_dismiss_call = build_compose_action_prop(ctx, node, "on-dismiss", env)?;

    let confirm_body = match on_confirm_call {
        Some(call) => format!("{state_ident} = false; {call}"),
        None => format!("{state_ident} = false"),
    };
    let dismiss_body = match on_dismiss_call {
        Some(call) => format!("{state_ident} = false; {call}"),
        None => format!("{state_ident} = false"),
    };

    let _ = writeln!(out, "{pad}if ({state_ident}) {{");
    let _ = writeln!(out, "{pad}    AlertDialog(");
    let _ = writeln!(out, "{pad}        modifier = Modifier.testTag({test_tag}),");
    if has_cancel {
        let _ = writeln!(out, "{pad}        onDismissRequest = {{ {dismiss_body} }},");
    } else {
        let _ = writeln!(out, "{pad}        onDismissRequest = {{}},");
    }
    let _ = writeln!(
        out,
        "{pad}        properties = DialogProperties(dismissOnBackPress = {has_cancel}, dismissOnClickOutside = false),"
    );
    let _ = writeln!(
        out,
        "{pad}        title = {{ BasicText(text = {title_expr}) }},"
    );
    if let Some(msg) = message_expr {
        let _ = writeln!(out, "{pad}        text = {{ BasicText(text = {msg}) }},");
    }
    let _ = writeln!(out, "{pad}        confirmButton = {{");
    let _ = writeln!(
        out,
        "{pad}            TextButton(onClick = {{ {confirm_body} }}) {{ BasicText(text = {confirm_label}) }}"
    );
    let _ = writeln!(out, "{pad}        }},");
    if let Some(cancel) = cancel_label {
        let _ = writeln!(out, "{pad}        dismissButton = {{");
        let _ = writeln!(
            out,
            "{pad}            TextButton(onClick = {{ {dismiss_body} }}) {{ BasicText(text = {cancel}) }}"
        );
        let _ = writeln!(out, "{pad}        }},");
    }
    let _ = writeln!(out, "{pad}    )");
    let _ = writeln!(out, "{pad}}}");
    Ok(())
}

fn emit_sheet_node(
    out: &mut String,
    ctx: &ScreenCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    indent: usize,
) -> Result<(), CompileError> {
    let pad = "    ".repeat(indent);
    let node_id = node.id.as_deref().unwrap_or("");
    let test_tag = emit_test_tag_expr(node_id, None);
    let bind_prop = node
        .prop("bind")
        .ok_or_else(|| CompileError::Internal("sheet node missing :bind".to_string()))?;
    let state_ident = match &bind_prop.value {
        PropValue::StateBind { name } => kotlin_ident(name),
        _ => {
            return Err(CompileError::Internal(
                "sheet :bind must be a state binding".to_string(),
            ));
        }
    };
    let on_dismiss = build_compose_action_prop(ctx, node, "on-dismiss", env)?;
    let dismiss_body = match on_dismiss {
        Some(call) => format!("{state_ident} = false; {call}"),
        None => format!("{state_ident} = false"),
    };
    let gap = match node.prop("gap") {
        Some(p) => emit_dp_prop(&ctx.emit, &p.value, env)?,
        None => "0.dp".to_string(),
    };
    let anchor = AlignAnchor::from_keyword_for_kind(ViewKind::VStack, prop_keyword(node, "align"));
    let align = compose_horizontal_alignment(anchor.horizontal);

    let bg_is_gradient = matches!(
        node.prop("bg").map(|p| &p.value),
        Some(PropValue::LinearGradient(_) | PropValue::RadialGradient(_))
    ) || node.states.iter().any(|s| {
        matches!(
            s.prop("bg").map(|p| &p.value),
            Some(PropValue::LinearGradient(_) | PropValue::RadialGradient(_))
        )
    });
    let has_backdrop_blur = node_has_prop_or_state(node, "backdrop-blur");
    let container_color = if bg_is_gradient || has_backdrop_blur || !node_has_prop_or_state(node, "bg") {
        "RefinelTokens.defaultSurface".to_string()
    } else {
        let base_bg =
            emit_stateful_color_prop(&ctx.emit, node, "bg", env, "RefinelTokens.defaultSurface")?;
        wrap_animated_prop("animateColorAsState", base_bg, node, &ctx.emit, env, "bg")
    };

    let (tl, tr, br, bl) = if node_has_uneven_radius(node) {
        emit_corner_radii_dp(&ctx.emit, node, env, "0.dp")?
    } else {
        let top_default = "16.dp".to_string();
        let top = if node_has_prop_or_state(node, "radius") {
            let r = emit_stateful_dp_prop(&ctx.emit, node, "radius", env, &top_default)?;
            wrap_animated_prop("animateDpAsState", r, node, &ctx.emit, env, "radius")
        } else {
            top_default
        };
        let bot = if node_has_prop_or_state(node, "radius") {
            top.clone()
        } else {
            "0.dp".to_string()
        };
        (top.clone(), top, bot.clone(), bot)
    };
    let shape_expr = format!(
        "RoundedCornerShape(topStart = {tl}, topEnd = {tr}, bottomEnd = {br}, bottomStart = {bl})"
    );

    let mut sheet_mod = format!("Modifier.testTag({test_tag})");
    append_shadow_modifier_with_default_radius(&mut sheet_mod, &ctx.emit, node, env, "16.dp")?;

    let mut col_mod = String::from("Modifier.fillMaxWidth()");
    if let Some(mh_prop) = node.prop("max-height") {
        let mh = emit_dp_prop(&ctx.emit, &mh_prop.value, env)?;
        let _ = write!(col_mod, ".heightIn(max = {mh})");
    }
    append_clip_modifier(&mut col_mod, &ctx.emit, node, env, &shape_expr, false)?;
    if bg_is_gradient || has_backdrop_blur {
        append_background_modifiers_with_default(
            &mut col_mod,
            &ctx.emit,
            node,
            env,
            "RefinelTokens.defaultSurface",
        )?;
    }
    append_border_modifier_with_default_radius(
        &mut col_mod,
        &ctx.emit,
        node,
        env,
        &shape_expr,
        "16.dp",
    )?;
    append_compose_padding(&mut col_mod, &ctx.emit, node, env, Some("20.dp"))?;
    append_visual_effects_modifiers(&mut col_mod, &ctx.emit, node, env)?;

    let state_var = format!("__sheetState_{}", ctx.emit.next_local_id());
    let layout_dir = prop_layout_direction(node);

    let _ = writeln!(out, "{pad}if ({state_ident}) {{");
    let _ = writeln!(
        out,
        "{pad}    val {state_var} = rememberModalBottomSheetState(skipPartiallyExpanded = true)"
    );
    let _ = writeln!(out, "{pad}    ModalBottomSheet(");
    let _ = writeln!(out, "{pad}        onDismissRequest = {{ {dismiss_body} }},");
    let _ = writeln!(out, "{pad}        sheetState = {state_var},");
    let _ = writeln!(out, "{pad}        containerColor = {container_color},");
    let _ = writeln!(out, "{pad}        dragHandle = null,");
    let _ = writeln!(out, "{pad}        shape = {shape_expr},");
    let _ = writeln!(out, "{pad}        modifier = {sheet_mod},");
    let _ = writeln!(out, "{pad}    ) {{");
    let inner_indent = if let Some(ld) = layout_dir {
        let _ = writeln!(
            out,
            "{pad}        CompositionLocalProvider(LocalLayoutDirection provides {ld}) {{"
        );
        indent + 3
    } else {
        indent + 2
    };
    let col_pad = "    ".repeat(inner_indent);
    let _ = writeln!(out, "{col_pad}Column(");
    let _ = writeln!(out, "{col_pad}    modifier = {col_mod},");
    let _ = writeln!(
        out,
        "{col_pad}    verticalArrangement = Arrangement.spacedBy({gap}),"
    );
    let _ = writeln!(out, "{col_pad}    horizontalAlignment = {align},");
    let _ = writeln!(out, "{col_pad}) {{");
    for child in &node.children {
        emit_view_node(
            out,
            ctx,
            child,
            env,
            None,
            inner_indent + 1,
            false,
            Some(ViewKind::VStack),
            false,
            false,
        )?;
    }
    let _ = writeln!(out, "{col_pad}}}");
    if layout_dir.is_some() {
        let _ = writeln!(out, "{pad}        }}");
    }
    let _ = writeln!(out, "{pad}    }}");
    let _ = writeln!(out, "{pad}}}");
    Ok(())
}

fn emit_dialog_node(
    out: &mut String,
    ctx: &ScreenCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    indent: usize,
) -> Result<(), CompileError> {
    let pad = "    ".repeat(indent);
    let node_id = node.id.as_deref().unwrap_or("");
    let test_tag = emit_test_tag_expr(node_id, None);
    let bind_prop = node
        .prop("bind")
        .ok_or_else(|| CompileError::Internal("dialog node missing :bind".to_string()))?;
    let state_ident = match &bind_prop.value {
        PropValue::StateBind { name } => kotlin_ident(name),
        _ => {
            return Err(CompileError::Internal(
                "dialog :bind must be a state binding".to_string(),
            ));
        }
    };
    let on_dismiss = build_compose_action_prop(ctx, node, "on-dismiss", env)?;
    let dismiss_expr = match node.prop("dismissible").map(|p| &p.value) {
        Some(PropValue::Literal(LiteralValue::Bool(b))) => {
            if *b {
                "true".to_string()
            } else {
                "false".to_string()
            }
        }
        Some(PropValue::Expr { expr, .. }) => {
            emit_expr(expr, env, Some(&ValueType::Bool), true, &ctx.emit)?
        }
        _ => "true".to_string(),
    };
    let dismiss_action = match on_dismiss {
        Some(call) => format!("{state_ident} = false; {call}"),
        None => format!("{state_ident} = false"),
    };
    let gap = match node.prop("gap") {
        Some(p) => emit_dp_prop(&ctx.emit, &p.value, env)?,
        None => "0.dp".to_string(),
    };
    let anchor = AlignAnchor::from_keyword_for_kind(ViewKind::VStack, prop_keyword(node, "align"));
    let align = compose_horizontal_alignment(anchor.horizontal);
    let max_w = match node.prop("max-width") {
        Some(p) => emit_dp_prop(&ctx.emit, &p.value, env)?,
        None => "420.dp".to_string(),
    };

    // Exact dialogCardModifier order (B5):
    // 1. padding(horizontal = 24.dp) + width(minOf(w, maxW)) OR fillMaxWidth().widthIn(max = maxW)
    // 2. shadow
    // 3. clip + bg (adaptive #FFFFFF / #1C1C1E default)
    // 4. border
    // 5. padding (default 20.dp) + testTag
    let mut card_mod = String::from("Modifier.padding(horizontal = 24.dp)");
    if let Some(w_prop) = node.prop("width") {
        if w_prop.is_fill() {
            let _ = write!(card_mod, ".fillMaxWidth().widthIn(max = {max_w})");
        } else if let Some(pct) = w_prop.percent() {
            let frac = format_number((pct / 100.0).clamp(0.0, 1.0));
            let _ = write!(card_mod, ".fillMaxWidth({frac}f).widthIn(max = {max_w})");
        } else {
            let w_dp = emit_dp_prop(&ctx.emit, &w_prop.value, env)?;
            let _ = write!(card_mod, ".width(minOf({w_dp}, {max_w}))");
        }
    } else {
        let _ = write!(card_mod, ".fillMaxWidth().widthIn(max = {max_w})");
    }
    if let Some(mh_prop) = node.prop("max-height") {
        let mh = emit_dp_prop(&ctx.emit, &mh_prop.value, env)?;
        let _ = write!(card_mod, ".heightIn(max = {mh})");
    }
    append_shadow_modifier_with_default_radius(&mut card_mod, &ctx.emit, node, env, "16.dp")?;
    let shape_expr = emit_corner_shape_compose(&ctx.emit, node, env, "16.dp")?;
    append_clip_modifier(&mut card_mod, &ctx.emit, node, env, &shape_expr, true)?;
    let dialog_bg_shape = if node_will_statically_clip(node, true) {
        None
    } else {
        Some(shape_expr.as_str())
    };
    if node_has_prop_or_state(node, "bg") || node_has_prop_or_state(node, "backdrop-blur") {
        append_background_modifiers_with_default_and_shape(
            &mut card_mod,
            &ctx.emit,
            node,
            env,
            "RefinelTokens.defaultSurface",
            dialog_bg_shape,
        )?;
    } else if let Some(shape) = dialog_bg_shape {
        let _ = write!(card_mod, ".background(RefinelTokens.defaultSurface, {shape})");
    } else {
        card_mod.push_str(".background(RefinelTokens.defaultSurface)");
    }
    append_border_modifier_with_default_radius(
        &mut card_mod,
        &ctx.emit,
        node,
        env,
        &shape_expr,
        "16.dp",
    )?;
    append_compose_padding(&mut card_mod, &ctx.emit, node, env, Some("20.dp"))?;
    append_visual_effects_modifiers(&mut card_mod, &ctx.emit, node, env)?;
    let _ = write!(card_mod, ".testTag({test_tag})");

    let layout_dir = prop_layout_direction(node);

    let _ = writeln!(out, "{pad}if ({state_ident}) {{");
    let is_static_true = dismiss_expr == "true";
    let is_static_false = dismiss_expr == "false";
    let dismiss_var = if !is_static_true && !is_static_false {
        let v = format!("__dlgDismissible_{}", ctx.emit.next_local_id());
        let _ = writeln!(out, "{pad}    val {v} = {dismiss_expr}");
        v
    } else {
        dismiss_expr.clone()
    };
    let on_dismiss_req = if is_static_true {
        dismiss_action
    } else if is_static_false {
        String::new()
    } else {
        format!("if ({dismiss_var}) {{ {dismiss_action} }}")
    };
    let _ = writeln!(out, "{pad}    Dialog(");
    let _ = writeln!(out, "{pad}        onDismissRequest = {{ {on_dismiss_req} }},");
    let _ = writeln!(out, "{pad}        properties = DialogProperties(");
    let _ = writeln!(out, "{pad}            dismissOnBackPress = {dismiss_var},");
    let _ = writeln!(out, "{pad}            dismissOnClickOutside = {dismiss_var},");
    let _ = writeln!(out, "{pad}            usePlatformDefaultWidth = false,");
    let _ = writeln!(out, "{pad}        ),");
    let _ = writeln!(out, "{pad}    ) {{");
    let inner_indent = if let Some(ld) = layout_dir {
        let _ = writeln!(
            out,
            "{pad}        CompositionLocalProvider(LocalLayoutDirection provides {ld}) {{"
        );
        indent + 3
    } else {
        indent + 2
    };
    let col_pad = "    ".repeat(inner_indent);
    let _ = writeln!(out, "{col_pad}Column(");
    let _ = writeln!(out, "{col_pad}    modifier = {card_mod},");
    let _ = writeln!(
        out,
        "{col_pad}    verticalArrangement = Arrangement.spacedBy({gap}),"
    );
    let _ = writeln!(out, "{col_pad}    horizontalAlignment = {align},");
    let _ = writeln!(out, "{col_pad}) {{");
    for child in &node.children {
        emit_view_node(
            out,
            ctx,
            child,
            env,
            None,
            inner_indent + 1,
            false,
            Some(ViewKind::VStack),
            false,
            false,
        )?;
    }
    let _ = writeln!(out, "{col_pad}}}");
    if layout_dir.is_some() {
        let _ = writeln!(out, "{pad}        }}");
    }
    let _ = writeln!(out, "{pad}    }}");
    let _ = writeln!(out, "{pad}}}");
    Ok(())
}

fn emit_hoisted_alerts(
    out: &mut String,
    ctx: &ScreenCtx<'_>,
    children: &[ViewNode],
    env: &HashMap<&str, ValueType>,
    key_suffix: Option<&str>,
    indent: usize,
) -> Result<(), CompileError> {
    for child in children {
        if child.kind == ViewKind::Alert {
            emit_alert_node(out, ctx, child, env, key_suffix, indent)?;
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn emit_lazy_child(
    out: &mut String,
    ctx: &ScreenCtx<'_>,
    child: &ViewNode,
    env: &HashMap<&str, ValueType>,
    key_suffix: Option<&str>,
    indent: usize,
    child_scroll_v: bool,
    child_scroll_h: bool,
) -> Result<(), CompileError> {
    let pad = "    ".repeat(indent);
    match child.kind {
        ViewKind::Alert | ViewKind::Sheet | ViewKind::Dialog => Ok(()),
        ViewKind::For => {
            let for_loop = child.for_loop.as_ref().ok_or_else(|| {
                CompileError::Internal("for view node missing loop info".to_string())
            })?;
            let body = child.children.first().ok_or_else(|| {
                CompileError::Internal("for view node missing body child".to_string())
            })?;
            let for_id = child.id.as_deref().unwrap_or("");
            let items_ty = infer_expr_type(ctx.app, ctx.emit.screen, &for_loop.items, env, None);
            let elem_ty = match &items_ty {
                Some(ValueType::List(inner)) => (**inner).clone(),
                _ => {
                    return Err(CompileError::Internal(format!(
                        "for view node '{for_id}' items expression did not infer to a list type"
                    )));
                }
            };
            let items_code = emit_expr(&for_loop.items, env, items_ty.as_ref(), true, &ctx.emit)?;
            let item_ident = kotlin_ident(&for_loop.item_name);

            let shadow_len = ctx.emit.shadow_len();
            let mut loop_env = env.clone();
            loop_env.insert(for_loop.item_name.as_str(), elem_ty);
            ctx.emit.push_shadow(&for_loop.item_name);

            let mut escaped_for_id = String::new();
            push_kotlin_escaped(&mut escaped_for_id, for_id);

            let res = if let Some(key_expr) = &for_loop.key {
                let key_var = ctx.emit.next_for_key_var();
                let key_code = emit_expr(key_expr, &loop_env, None, true, &ctx.emit)?;
                let next_suffix = match key_suffix {
                    Some(existing) => format!("{existing}#${{{key_var}}}"),
                    None => format!("#${{{key_var}}}"),
                };
                let _ = writeln!(out, "{pad}items(");
                let _ = writeln!(out, "{pad}    items = {items_code},");
                let _ = writeln!(
                    out,
                    "{pad}    key = {{ {item_ident} -> \"f:{escaped_for_id}:${{{key_code}}}\" }},"
                );
                let _ = writeln!(out, "{pad}) {{ {item_ident} ->");
                let _ = writeln!(out, "{pad}    val {key_var} = {key_code}");
                emit_view_node(
                    out,
                    ctx,
                    body,
                    &loop_env,
                    Some(&next_suffix),
                    indent + 1,
                    false,
                    None,
                    child_scroll_v,
                    child_scroll_h,
                )?;
                let _ = writeln!(out, "{pad}}}");
                Ok(())
            } else {
                let next_suffix = match key_suffix {
                    Some(existing) => format!("{existing}#${{__idx}}"),
                    None => "#${__idx}".to_string(),
                };
                let _ = writeln!(out, "{pad}itemsIndexed(");
                let _ = writeln!(out, "{pad}    items = {items_code},");
                let _ = writeln!(
                    out,
                    "{pad}    key = {{ __idx, _ -> \"f:{escaped_for_id}:$__idx\" }},"
                );
                let _ = writeln!(out, "{pad}) {{ __idx, {item_ident} ->");
                emit_view_node(
                    out,
                    ctx,
                    body,
                    &loop_env,
                    Some(&next_suffix),
                    indent + 1,
                    false,
                    None,
                    child_scroll_v,
                    child_scroll_h,
                )?;
                let _ = writeln!(out, "{pad}}}");
                Ok(())
            };
            ctx.emit.pop_shadow_to(shadow_len);
            res
        }
        ViewKind::If => {
            let cond = child.condition.as_ref().ok_or_else(|| {
                CompileError::Internal("if view node missing condition".to_string())
            })?;
            let cond_code = emit_expr(cond, env, Some(&ValueType::Bool), true, &ctx.emit)?;
            let _ = writeln!(out, "{pad}if ({cond_code}) {{");
            emit_lazy_child(
                out,
                ctx,
                &child.children[0],
                env,
                key_suffix,
                indent + 1,
                child_scroll_v,
                child_scroll_h,
            )?;
            if let Some(else_node) = child.children.get(1) {
                let _ = writeln!(out, "{pad}}} else {{");
                emit_lazy_child(
                    out,
                    ctx,
                    else_node,
                    env,
                    key_suffix,
                    indent + 1,
                    child_scroll_v,
                    child_scroll_h,
                )?;
            }
            let _ = writeln!(out, "{pad}}}");
            Ok(())
        }
        _ => {
            let static_id = child.id.as_deref().unwrap_or("");
            let mut escaped_id = String::new();
            push_kotlin_escaped(&mut escaped_id, static_id);
            if let Some(vis_prop) = child.prop("visible") {
                match &vis_prop.value {
                    PropValue::Literal(LiteralValue::Bool(false)) => return Ok(()),
                    PropValue::Expr { expr, .. } => {
                        let cond_code =
                            emit_expr(expr, env, Some(&ValueType::Bool), true, &ctx.emit)?;
                        let _ = writeln!(out, "{pad}if ({cond_code}) {{");
                        let _ = writeln!(out, "{pad}    item(key = \"s:{escaped_id}\") {{");
                        emit_view_node_inner(
                            out,
                            ctx,
                            child,
                            env,
                            key_suffix,
                            indent + 2,
                            false,
                            None,
                            child_scroll_v,
                            child_scroll_h,
                        )?;
                        let _ = writeln!(out, "{pad}    }}");
                        let _ = writeln!(out, "{pad}}}");
                        return Ok(());
                    }
                    _ => {}
                }
            }
            let _ = writeln!(out, "{pad}item(key = \"s:{escaped_id}\") {{");
            emit_view_node_inner(
                out,
                ctx,
                child,
                env,
                key_suffix,
                indent + 1,
                false,
                None,
                child_scroll_v,
                child_scroll_h,
            )?;
            let _ = writeln!(out, "{pad}}}");
            Ok(())
        }
    }
}

fn node_has_pull_refresh(node: &ViewNode) -> bool {
    node.prop("on-refresh").is_some()
        && matches!(
            ScrollAxis::from_node(node),
            ScrollAxis::Vertical | ScrollAxis::Both
        )
}

#[allow(clippy::too_many_arguments)]
fn build_pull_refresh_modifiers(
    ctx: &ScreenCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    is_root: bool,
    test_tag: &str,
    node_id: &str,
    parent_stack: Option<ViewKind>,
    skip_scroll: bool,
) -> Result<(String, String), CompileError> {
    let mut outer = String::from("Modifier");
    if let Some(w) = emit_flex_weight_modifier(&ctx.emit, node, env, parent_stack)? {
        outer.push_str(&w);
    }
    append_compose_margin(&mut outer, &ctx.emit, node, env)?;
    append_size_modifiers(&mut outer, &ctx.emit, node, env, is_root, parent_stack)?;
    append_z_index_modifier(&mut outer, &ctx.emit, node, env)?;

    let mut inner = String::from("Modifier");
    let has_bounded_h = is_root
        || node.prop("height").is_some()
        || (matches!(parent_stack, Some(ViewKind::VStack)) && node.prop("flex").is_some());
    let has_bounded_w = node.prop("width").is_some()
        || node.kind == ViewKind::Grid
        || (matches!(parent_stack, Some(ViewKind::HStack)) && node.prop("flex").is_some());
    if has_bounded_h {
        inner.push_str(".fillMaxSize()");
    } else if has_bounded_w {
        inner.push_str(".fillMaxWidth()");
    }
    append_offset_modifier(&mut inner, &ctx.emit, node, env)?;
    append_shadow_modifier(&mut inner, &ctx.emit, node, env)?;
    let shape_expr = emit_corner_shape_compose(&ctx.emit, node, env, "0.dp")?;
    append_clip_modifier(&mut inner, &ctx.emit, node, env, &shape_expr, false)?;
    append_background_modifiers(&mut inner, &ctx.emit, node, env)?;
    append_border_modifier(&mut inner, &ctx.emit, node, env, &shape_expr)?;
    append_compose_gesture_modifier(&mut inner, ctx, node, env, node_id)?;
    if !skip_scroll {
        match ScrollAxis::from_node(node) {
            ScrollAxis::Vertical => inner.push_str(".verticalScroll(rememberScrollState())"),
            ScrollAxis::Horizontal => inner.push_str(".horizontalScroll(rememberScrollState())"),
            ScrollAxis::Both => {
                inner.push_str(
                    ".verticalScroll(rememberScrollState()).horizontalScroll(rememberScrollState())",
                );
            }
            ScrollAxis::None => {}
        }
    }
    append_ignores_safe_area_modifier(&mut inner, node, is_root);
    append_compose_padding(&mut inner, &ctx.emit, node, env, Some("0.dp"))?;
    append_visual_effects_modifiers(&mut inner, &ctx.emit, node, env)?;
    append_interaction_track_modifiers(&mut inner, &ctx.emit, node, test_tag);
    if let Some(anim) = compose_animation_modifier(node, &ctx.emit) {
        inner.push_str(&anim);
    }
    append_a11y_modifiers(&mut inner, &ctx.emit, node, env)?;
    let _ = write!(inner, ".testTag({test_tag})");
    Ok((outer, inner))
}

fn open_pull_refresh_box(
    out: &mut String,
    ctx: &ScreenCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    outer_modifier: &str,
    pad: &str,
) -> Result<(), CompileError> {
    let ref_var = format!("__refinelRefreshing_{}", ctx.emit.next_local_id());
    let (raw_call, is_async) = build_compose_raw_action_call(ctx, node, "on-refresh", env)?
        .ok_or_else(|| CompileError::Internal("on-refresh must be an action call".to_string()))?;
    let _ = writeln!(
        out,
        "{pad}var {ref_var} by remember {{ mutableStateOf(false) }}"
    );
    let _ = writeln!(out, "{pad}PullToRefreshBox(");
    let _ = writeln!(out, "{pad}    isRefreshing = {ref_var},");
    let _ = writeln!(out, "{pad}    onRefresh = {{");
    let _ = writeln!(out, "{pad}        if (!{ref_var}) {{");
    let _ = writeln!(out, "{pad}            {ref_var} = true");
    if is_async {
        let _ = writeln!(out, "{pad}            coroutineScope.launch {{");
        let _ = writeln!(out, "{pad}                try {{ {raw_call} }} finally {{ {ref_var} = false }}");
        let _ = writeln!(out, "{pad}            }}");
    } else {
        let _ = writeln!(out, "{pad}            try {{ {raw_call} }} finally {{ {ref_var} = false }}");
    }
    let _ = writeln!(out, "{pad}        }}");
    let _ = writeln!(out, "{pad}    }},");
    let _ = writeln!(out, "{pad}    modifier = {outer_modifier},");
    let _ = writeln!(out, "{pad}) {{");
    Ok(())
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
    ancestor_scroll_v: bool,
    ancestor_scroll_h: bool,
    pad: &str,
    node_id: &str,
    test_tag: &str,
) -> Result<(), CompileError> {
    let scroll_axis = ScrollAxis::from_node(node);
    let child_scroll_v =
        ancestor_scroll_v || matches!(scroll_axis, ScrollAxis::Vertical | ScrollAxis::Both);
    let child_scroll_h =
        ancestor_scroll_h || matches!(scroll_axis, ScrollAxis::Horizontal | ScrollAxis::Both);
    let lazy_kind = should_use_lazy_list(node, ancestor_scroll_v, ancestor_scroll_h);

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
            let is_lazy = lazy_kind == Some(ViewKind::VStack);
            let has_ptr = node_has_pull_refresh(node);
            let (modifier, c_indent, c_pad) = if has_ptr {
                let (outer_mod, inner_mod) = build_pull_refresh_modifiers(
                    ctx,
                    node,
                    env,
                    is_root,
                    test_tag,
                    node_id,
                    parent_stack,
                    is_lazy,
                )?;
                open_pull_refresh_box(out, ctx, node, env, &outer_mod, pad)?;
                (inner_mod, indent + 1, "    ".repeat(indent + 1))
            } else {
                let m = build_container_modifier(
                    ctx,
                    node,
                    env,
                    is_root,
                    test_tag,
                    node_id,
                    parent_stack,
                    is_lazy,
                )?;
                (m, indent, pad.to_string())
            };
            if is_lazy {
                let _ = writeln!(out, "{c_pad}LazyColumn(");
                let _ = writeln!(out, "{c_pad}    modifier = {modifier},");
                let _ = writeln!(
                    out,
                    "{c_pad}    verticalArrangement = {vertical_arrangement},"
                );
                let _ = writeln!(out, "{c_pad}    horizontalAlignment = {align},");
                let _ = writeln!(out, "{c_pad}) {{");
                for child in &node.children {
                    emit_lazy_child(
                        out,
                        ctx,
                        child,
                        env,
                        key_suffix,
                        c_indent + 1,
                        child_scroll_v,
                        child_scroll_h,
                    )?;
                }
                let _ = writeln!(out, "{c_pad}}}");
            } else {
                let _ = writeln!(out, "{c_pad}Column(");
                let _ = writeln!(out, "{c_pad}    modifier = {modifier},");
                let _ = writeln!(
                    out,
                    "{c_pad}    verticalArrangement = {vertical_arrangement},"
                );
                let _ = writeln!(out, "{c_pad}    horizontalAlignment = {align},");
                let _ = writeln!(out, "{c_pad}) {{");
                for child in &node.children {
                    if matches!(child.kind, ViewKind::Alert | ViewKind::Sheet | ViewKind::Dialog) {
                        continue;
                    }
                    emit_view_node(
                        out,
                        ctx,
                        child,
                        env,
                        key_suffix,
                        c_indent + 1,
                        false,
                        Some(ViewKind::VStack),
                        child_scroll_v,
                        child_scroll_h,
                    )?;
                }
                let _ = writeln!(out, "{c_pad}}}");
            }
            if has_ptr {
                let _ = writeln!(out, "{pad}}}");
            }
            emit_hoisted_alerts(out, ctx, &node.children, env, key_suffix, indent)?;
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
            let is_lazy = lazy_kind == Some(ViewKind::HStack);
            let modifier = build_container_modifier(
                ctx,
                node,
                env,
                is_root,
                test_tag,
                node_id,
                parent_stack,
                is_lazy,
            )?;
            if is_lazy {
                let _ = writeln!(out, "{pad}LazyRow(");
                let _ = writeln!(out, "{pad}    modifier = {modifier},");
                let _ = writeln!(
                    out,
                    "{pad}    horizontalArrangement = {horizontal_arrangement},"
                );
                let _ = writeln!(out, "{pad}    verticalAlignment = {align},");
                let _ = writeln!(out, "{pad}) {{");
                for child in &node.children {
                    emit_lazy_child(
                        out,
                        ctx,
                        child,
                        env,
                        key_suffix,
                        indent + 1,
                        child_scroll_v,
                        child_scroll_h,
                    )?;
                }
                let _ = writeln!(out, "{pad}}}");
            } else {
                if compose_container_wrap(node) {
                    let _ = writeln!(out, "{pad}@OptIn(ExperimentalLayoutApi::class)");
                    let _ = writeln!(out, "{pad}FlowRow(");
                    let _ = writeln!(out, "{pad}    modifier = {modifier},");
                    let _ = writeln!(
                        out,
                        "{pad}    horizontalArrangement = {horizontal_arrangement},"
                    );
                    let _ = writeln!(
                        out,
                        "{pad}    verticalArrangement = Arrangement.spacedBy({spacing}),"
                    );
                    let _ = writeln!(out, "{pad}) {{");
                } else {
                    let _ = writeln!(out, "{pad}Row(");
                    let _ = writeln!(out, "{pad}    modifier = {modifier},");
                    let _ = writeln!(
                        out,
                        "{pad}    horizontalArrangement = {horizontal_arrangement},"
                    );
                    let _ = writeln!(out, "{pad}    verticalAlignment = {align},");
                    let _ = writeln!(out, "{pad}) {{");
                }
                for child in &node.children {
                    if matches!(child.kind, ViewKind::Alert | ViewKind::Sheet | ViewKind::Dialog) {
                        continue;
                    }
                    emit_view_node(
                        out,
                        ctx,
                        child,
                        env,
                        key_suffix,
                        indent + 1,
                        false,
                        Some(ViewKind::HStack),
                        child_scroll_v,
                        child_scroll_h,
                    )?;
                }
                let _ = writeln!(out, "{pad}}}");
            }
            emit_hoisted_alerts(out, ctx, &node.children, env, key_suffix, indent)?;
        }
        ViewKind::Box | ViewKind::ZStack => {
            let align = compose_box_alignment(AlignAnchor::from_keyword_for_kind(
                node.kind,
                prop_keyword(node, "align"),
            ));
            let has_ptr = node_has_pull_refresh(node);
            let (modifier, c_indent, c_pad) = if has_ptr {
                let (outer_mod, inner_mod) = build_pull_refresh_modifiers(
                    ctx,
                    node,
                    env,
                    is_root,
                    test_tag,
                    node_id,
                    parent_stack,
                    false,
                )?;
                open_pull_refresh_box(out, ctx, node, env, &outer_mod, pad)?;
                (inner_mod, indent + 1, "    ".repeat(indent + 1))
            } else {
                let m = build_container_modifier(
                    ctx,
                    node,
                    env,
                    is_root,
                    test_tag,
                    node_id,
                    parent_stack,
                    false,
                )?;
                (m, indent, pad.to_string())
            };
            let _ = writeln!(out, "{c_pad}Box(");
            let _ = writeln!(out, "{c_pad}    modifier = {modifier},");
            let _ = writeln!(out, "{c_pad}    contentAlignment = {align},");
            let _ = writeln!(out, "{c_pad}) {{");
            for child in &node.children {
                if matches!(child.kind, ViewKind::Alert | ViewKind::Sheet | ViewKind::Dialog) {
                    continue;
                }
                emit_view_node(
                    out,
                    ctx,
                    child,
                    env,
                    key_suffix,
                    c_indent + 1,
                    false,
                    Some(ViewKind::Box),
                    child_scroll_v,
                    child_scroll_h,
                )?;
            }
            let _ = writeln!(out, "{c_pad}}}");
            if has_ptr {
                let _ = writeln!(out, "{pad}}}");
            }
            emit_hoisted_alerts(out, ctx, &node.children, env, key_suffix, indent)?;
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
            let has_ptr = node_has_pull_refresh(node);
            let (modifier, c_indent, c_pad) = if has_ptr {
                let (outer_mod, inner_mod) = build_pull_refresh_modifiers(
                    ctx,
                    node,
                    env,
                    is_root,
                    test_tag,
                    node_id,
                    parent_stack,
                    false,
                )?;
                open_pull_refresh_box(out, ctx, node, env, &outer_mod, pad)?;
                (inner_mod, indent + 1, "    ".repeat(indent + 1))
            } else {
                let m = build_container_modifier(
                    ctx,
                    node,
                    env,
                    is_root,
                    test_tag,
                    node_id,
                    parent_stack,
                    false,
                )?;
                (m, indent, pad.to_string())
            };
            let _ = writeln!(out, "{c_pad}RefinelGrid(");
            let _ = writeln!(out, "{c_pad}    columns = {cols_expr},");
            let _ = writeln!(out, "{c_pad}    columnGap = {col_gap},");
            let _ = writeln!(out, "{c_pad}    rowGap = {row_gap},");
            let _ = writeln!(out, "{c_pad}    horizontalAlignment = {h_align},");
            let _ = writeln!(out, "{c_pad}    verticalAlignment = {v_align},");
            let _ = writeln!(out, "{c_pad}    modifier = {modifier},");
            let _ = writeln!(out, "{c_pad}) {{");
            for child in &node.children {
                if matches!(child.kind, ViewKind::Alert | ViewKind::Sheet | ViewKind::Dialog) {
                    continue;
                }
                emit_view_node(
                    out,
                    ctx,
                    child,
                    env,
                    key_suffix,
                    c_indent + 1,
                    false,
                    Some(ViewKind::Grid),
                    child_scroll_v,
                    child_scroll_h,
                )?;
            }
            let _ = writeln!(out, "{c_pad}}}");
            if has_ptr {
                let _ = writeln!(out, "{pad}}}");
            }
            emit_hoisted_alerts(out, ctx, &node.children, env, key_suffix, indent)?;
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
            let fg_raw = emit_stateful_color_prop(
                &ctx.emit,
                node,
                "color",
                env,
                "RefinelTokens.defaultForeground",
            )?;
            let fg = wrap_animated_prop("animateColorAsState", fg_raw, node, &ctx.emit, env, "color");
            let modifier = build_leaf_modifier(
                ctx,
                node,
                env,
                is_root,
                test_tag,
                node_id,
                None,
                false,
                parent_stack,
                None,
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
                let raw_text_expr = emit_stateful_string_prop(&ctx.emit, node, "value", env, "\"\"")?;
                let text_expr = emit_compose_text_transform_expr(&ctx.emit, node, env, raw_text_expr)?;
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
                Some(lp) => {
                    let raw = emit_string_prop(&ctx.emit, &lp.value, env)?;
                    emit_compose_text_transform_expr(&ctx.emit, node, env, raw)?
                }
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
            let fg_raw = emit_stateful_color_prop(
                &ctx.emit,
                node,
                "color",
                env,
                "RefinelTokens.defaultForeground",
            )?;
            let fg = wrap_animated_prop("animateColorAsState", fg_raw, node, &ctx.emit, env, "color");

            let click_body = build_compose_tap_body(ctx, node, env, node_id)?;
            let has_disabled = node_has_prop_or_state(node, "disabled");
            let disabled_expr = if has_disabled {
                Some(emit_stateful_bool_prop(&ctx.emit, node, "disabled", env, false)?)
            } else {
                None
            };
            let extra_style_fields = emit_compose_extra_text_style(&ctx.emit, node, env, &size)?;

            let mut modifier = String::from("Modifier");
            if let Some(w) = emit_flex_weight_modifier(&ctx.emit, node, env, parent_stack)? {
                modifier.push_str(&w);
            }
            append_compose_margin(&mut modifier, &ctx.emit, node, env)?;
            append_size_modifiers(
                &mut modifier,
                &ctx.emit,
                node,
                env,
                is_root,
                parent_stack,
            )?;
            append_offset_modifier(&mut modifier, &ctx.emit, node, env)?;
            append_shadow_modifier(&mut modifier, &ctx.emit, node, env)?;
            let shape_expr = emit_corner_shape_compose(&ctx.emit, node, env, "0.dp")?;
            append_clip_modifier(&mut modifier, &ctx.emit, node, env, &shape_expr, true)?;
            append_background_modifiers(&mut modifier, &ctx.emit, node, env)?;
            append_border_modifier(&mut modifier, &ctx.emit, node, env, &shape_expr)?;
            if let Some(dis) = &disabled_expr {
                if click_body.is_empty() {
                    let _ = write!(modifier, ".clickable(enabled = !({dis})) {{}}");
                } else {
                    let _ = write!(
                        modifier,
                        ".clickable(enabled = !({dis})) {{ {click_body} }}"
                    );
                }
            } else if click_body.is_empty() {
                modifier.push_str(".clickable {}");
            } else {
                let _ = write!(modifier, ".clickable {{ {click_body} }}");
            }
            append_ignores_safe_area_modifier(&mut modifier, node, is_root);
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
            append_z_index_modifier(&mut modifier, &ctx.emit, node, env)?;
            append_visual_effects_modifiers(&mut modifier, &ctx.emit, node, env)?;
            append_interaction_track_modifiers(&mut modifier, &ctx.emit, node, test_tag);
            if let Some(anim) = compose_animation_modifier(node, &ctx.emit) {
                modifier.push_str(&anim);
            }
            append_a11y_modifiers(&mut modifier, &ctx.emit, node, env)?;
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
                        child_scroll_v,
                        child_scroll_h,
                    )?;
                }
            } else if let Some(icon_name) = prop_icon(node) {
                let icon_dp = match node.prop("size") {
                    Some(p) => emit_dp_prop(&ctx.emit, &p.value, env)?,
                    None => "16.dp".to_string(),
                };
                let icon_call = compose_icon_expr(icon_name, &icon_dp, &fg);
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
                        for field in &extra_style_fields {
                            let _ = writeln!(out, "{pad}                    {field},");
                        }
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
                        for field in &extra_style_fields {
                            let _ = writeln!(out, "{pad}                {field},");
                        }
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
                for field in &extra_style_fields {
                    let _ = writeln!(out, "{pad}            {field},");
                }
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
            let fg = emit_stateful_color_prop(
                &ctx.emit,
                node,
                "color",
                env,
                "RefinelTokens.defaultForeground",
            )?;
            let extra_style_fields = emit_compose_extra_text_style(&ctx.emit, node, env, &size)?;
            let has_disabled = node_has_prop_or_state(node, "disabled");
            let disabled_expr = if has_disabled {
                Some(emit_stateful_bool_prop(&ctx.emit, node, "disabled", env, false)?)
            } else {
                None
            };
            let modifier = build_leaf_modifier(
                ctx,
                node,
                env,
                is_root,
                test_tag,
                node_id,
                Some("horizontal = 12.dp, vertical = 10.dp"),
                true,
                parent_stack,
                None,
            )?;

            let submit_body = build_compose_submit_body(ctx, node, env, node_id)?;
            let ime_kw = prop_keyword(node, "ime-action");
            let (ime_const, ime_action_param) = compose_ime_action(ime_kw);
            let kb_type = compose_keyboard_type(prop_keyword(node, "keyboard-type"));
            let max_len = emit_max_length_expr(&ctx.emit, node, env)?;
            let on_change_body = build_compose_on_change_body(ctx, node, env, node_id)?;

            let _ = writeln!(out, "{pad}BasicTextField(");
            let _ = writeln!(out, "{pad}    value = {state_ident},");
            if let Some(ml) = max_len {
                if let Some(change) = on_change_body {
                    let _ = writeln!(
                        out,
                        "{pad}    onValueChange = {{ __next -> val __trunc = refinelTruncateScalars(__next, {ml}); if (__trunc != {state_ident}) {{ {state_ident} = __trunc; {change} }} }},"
                    );
                } else {
                    let _ = writeln!(
                        out,
                        "{pad}    onValueChange = {{ __next -> val __trunc = refinelTruncateScalars(__next, {ml}); if (__trunc != {state_ident}) {{ {state_ident} = __trunc }} }},"
                    );
                }
            } else if let Some(change) = on_change_body {
                let _ = writeln!(out, "{pad}    onValueChange = {{ {state_ident} = it; {change} }},");
            } else {
                let _ = writeln!(out, "{pad}    onValueChange = {{ {state_ident} = it }},");
            }
            if let Some(dis) = disabled_expr {
                let _ = writeln!(out, "{pad}    enabled = !({dis}),");
            }
            let _ = writeln!(out, "{pad}    singleLine = true,");
            if kb_type.is_some() || submit_body.is_some() || ime_kw.is_some() {
                let mut ko_args = Vec::new();
                if let Some(kt) = kb_type {
                    ko_args.push(format!("keyboardType = {kt}"));
                }
                if submit_body.is_some() || ime_kw.is_some() {
                    ko_args.push(format!("imeAction = {ime_const}"));
                }
                let _ = writeln!(
                    out,
                    "{pad}    keyboardOptions = KeyboardOptions({}),",
                    ko_args.join(", ")
                );
            }
            if let Some(body) = submit_body {
                let _ = writeln!(
                    out,
                    "{pad}    keyboardActions = KeyboardActions({ime_action_param} = {{ {body} }}),"
                );
            }
            let _ = writeln!(out, "{pad}    textStyle = TextStyle(");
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
                _ => {
                    return Err(CompileError::Internal(
                        "text-area :bind must be a state binding".to_string(),
                    ));
                }
            };
            let rows = match node.prop("rows").map(|p| &p.value) {
                Some(PropValue::Literal(LiteralValue::Int(i))) => (*i).max(1),
                _ => 4,
            };
            let size = match node.prop("size") {
                Some(p) => emit_sp_prop(&ctx.emit, &p.value, env)?,
                None => "15.sp".to_string(),
            };
            let weight = kotlin_font_weight(prop_keyword(node, "weight").unwrap_or("regular"));
            let family = emit_font_family(node);
            let fg = emit_stateful_color_prop(
                &ctx.emit,
                node,
                "color",
                env,
                "RefinelTokens.defaultForeground",
            )?;
            let extra_style_fields = emit_compose_extra_text_style(&ctx.emit, node, env, &size)?;
            let has_disabled = node_has_prop_or_state(node, "disabled");
            let disabled_expr = if has_disabled {
                Some(emit_stateful_bool_prop(&ctx.emit, node, "disabled", env, false)?)
            } else {
                None
            };
            let modifier = build_leaf_modifier(
                ctx,
                node,
                env,
                is_root,
                test_tag,
                node_id,
                Some("horizontal = 12.dp, vertical = 10.dp"),
                true,
                parent_stack,
                None,
            )?;
            let kb_type = compose_keyboard_type(prop_keyword(node, "keyboard-type"));
            let max_len = emit_max_length_expr(&ctx.emit, node, env)?;
            let on_change_body = build_compose_on_change_body(ctx, node, env, node_id)?;
            let _ = writeln!(out, "{pad}BasicTextField(");
            let _ = writeln!(out, "{pad}    value = {state_ident},");
            if let Some(ml) = max_len {
                if let Some(change) = on_change_body {
                    let _ = writeln!(
                        out,
                        "{pad}    onValueChange = {{ __next -> val __trunc = refinelTruncateScalars(__next, {ml}); if (__trunc != {state_ident}) {{ {state_ident} = __trunc; {change} }} }},"
                    );
                } else {
                    let _ = writeln!(
                        out,
                        "{pad}    onValueChange = {{ __next -> val __trunc = refinelTruncateScalars(__next, {ml}); if (__trunc != {state_ident}) {{ {state_ident} = __trunc }} }},"
                    );
                }
            } else if let Some(change) = on_change_body {
                let _ = writeln!(out, "{pad}    onValueChange = {{ {state_ident} = it; {change} }},");
            } else {
                let _ = writeln!(out, "{pad}    onValueChange = {{ {state_ident} = it }},");
            }
            if let Some(dis) = disabled_expr {
                let _ = writeln!(out, "{pad}    enabled = !({dis}),");
            }
            let _ = writeln!(out, "{pad}    singleLine = false,");
            let _ = writeln!(out, "{pad}    minLines = {rows},");
            if let Some(kt) = kb_type {
                let _ = writeln!(
                    out,
                    "{pad}    keyboardOptions = KeyboardOptions(keyboardType = {kt}),"
                );
            }
            let _ = writeln!(out, "{pad}    textStyle = TextStyle(");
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
            let _ = writeln!(out, "{pad}    modifier = {modifier},");
            let _ = writeln!(out, "{pad}    decorationBox = {{ inner ->");
            let _ = writeln!(out, "{pad}        Box {{");
            let _ = writeln!(
                out,
                "{pad}            if ({state_ident}.isEmpty()) {{ BasicText(text = {placeholder_expr}, style = TextStyle(fontSize = {size}, fontWeight = {weight}, fontFamily = {family}, color = {fg}.copy(alpha = 0.5f))) }}"
            );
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
                _ => {
                    return Err(CompileError::Internal(
                        "password-field :bind must be a state binding".to_string(),
                    ));
                }
            };
            let size = match node.prop("size") {
                Some(p) => emit_sp_prop(&ctx.emit, &p.value, env)?,
                None => "16.sp".to_string(),
            };
            let weight = kotlin_font_weight(prop_keyword(node, "weight").unwrap_or("regular"));
            let family = emit_font_family(node);
            let fg = emit_stateful_color_prop(
                &ctx.emit,
                node,
                "color",
                env,
                "RefinelTokens.defaultForeground",
            )?;
            let extra_style_fields = emit_compose_extra_text_style(&ctx.emit, node, env, &size)?;
            let has_disabled = node_has_prop_or_state(node, "disabled");
            let disabled_expr = if has_disabled {
                Some(emit_stateful_bool_prop(&ctx.emit, node, "disabled", env, false)?)
            } else {
                None
            };
            let modifier = build_leaf_modifier(
                ctx,
                node,
                env,
                is_root,
                test_tag,
                node_id,
                Some("horizontal = 12.dp, vertical = 10.dp"),
                true,
                parent_stack,
                None,
            )?;
            let submit_body = build_compose_submit_body(ctx, node, env, node_id)?;
            let ime_kw = prop_keyword(node, "ime-action");
            let (ime_const, ime_action_param) = compose_ime_action(ime_kw);
            let max_len = emit_max_length_expr(&ctx.emit, node, env)?;
            let on_change_body = build_compose_on_change_body(ctx, node, env, node_id)?;

            let _ = writeln!(out, "{pad}BasicTextField(");
            let _ = writeln!(out, "{pad}    value = {state_ident},");
            if let Some(ml) = max_len {
                if let Some(change) = on_change_body {
                    let _ = writeln!(
                        out,
                        "{pad}    onValueChange = {{ __next -> val __trunc = refinelTruncateScalars(__next, {ml}); if (__trunc != {state_ident}) {{ {state_ident} = __trunc; {change} }} }},"
                    );
                } else {
                    let _ = writeln!(
                        out,
                        "{pad}    onValueChange = {{ __next -> val __trunc = refinelTruncateScalars(__next, {ml}); if (__trunc != {state_ident}) {{ {state_ident} = __trunc }} }},"
                    );
                }
            } else if let Some(change) = on_change_body {
                let _ = writeln!(out, "{pad}    onValueChange = {{ {state_ident} = it; {change} }},");
            } else {
                let _ = writeln!(out, "{pad}    onValueChange = {{ {state_ident} = it }},");
            }
            if let Some(dis) = disabled_expr {
                let _ = writeln!(out, "{pad}    enabled = !({dis}),");
            }
            let _ = writeln!(out, "{pad}    singleLine = true,");
            let _ = writeln!(
                out,
                "{pad}    visualTransformation = PasswordVisualTransformation(),"
            );
            if submit_body.is_some() || ime_kw.is_some() {
                let _ = writeln!(
                    out,
                    "{pad}    keyboardOptions = KeyboardOptions(imeAction = {ime_const}),"
                );
            }
            if let Some(body) = submit_body {
                let _ = writeln!(
                    out,
                    "{pad}    keyboardActions = KeyboardActions({ime_action_param} = {{ {body} }}),"
                );
            }
            let _ = writeln!(out, "{pad}    textStyle = TextStyle(");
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
            let _ = writeln!(out, "{pad}    modifier = {modifier},");
            let _ = writeln!(out, "{pad}    decorationBox = {{ inner ->");
            let _ = writeln!(
                out,
                "{pad}        Box(contentAlignment = Alignment.CenterStart) {{"
            );
            let _ = writeln!(
                out,
                "{pad}            if ({state_ident}.isEmpty()) {{ BasicText(text = {placeholder_expr}, style = TextStyle(fontSize = {size}, fontWeight = {weight}, fontFamily = {family}, color = {fg}.copy(alpha = 0.5f))) }}"
            );
            let _ = writeln!(out, "{pad}            inner()");
            let _ = writeln!(out, "{pad}        }}");
            let _ = writeln!(out, "{pad}    }},");
            let _ = writeln!(out, "{pad})");
        }
        ViewKind::Image => {
            let emit_src = |v: &PropValue| -> Result<String, CompileError> {
                match v {
                    PropValue::AssetRef { name, .. } => {
                        let path = ctx
                            .app
                            .find_asset(name)
                            .map(|a| a.path.as_str())
                            .unwrap_or(name.as_str());
                        Ok(kotlin_string_literal(path))
                    }
                    PropValue::Literal(LiteralValue::Str(s)) => Ok(kotlin_string_literal(s)),
                    PropValue::Expr { expr, .. } => {
                        emit_expr(expr, env, Some(&ValueType::String), true, &ctx.emit)
                    }
                    _ => Ok("\"\"".to_string()),
                }
            };
            let base_src = match node.prop("src") {
                Some(p) => emit_src(&p.value)?,
                None => "\"\"".to_string(),
            };
            let src_expr = emit_stateful_expr_kt(&ctx.emit, node, "src", env, base_src, emit_src)?;
            let alt_expr = emit_stateful_string_prop(&ctx.emit, node, "alt", env, "\"\"")?;
            let content_scale = match prop_keyword(node, "fit") {
                Some("contain") => "ContentScale.Fit",
                Some("fill") => "ContentScale.FillBounds",
                _ => "ContentScale.Crop",
            };
            let modifier = build_leaf_modifier(
                ctx,
                node,
                env,
                is_root,
                test_tag,
                node_id,
                None,
                false,
                parent_stack,
                None,
            )?;
            let _ = writeln!(out, "{pad}RefinelImage(");
            let _ = writeln!(out, "{pad}    src = {src_expr},");
            let _ = writeln!(out, "{pad}    alt = {alt_expr},");
            let _ = writeln!(out, "{pad}    contentScale = {content_scale},");
            let _ = writeln!(out, "{pad}    modifier = {modifier},");
            let _ = writeln!(out, "{pad})");
        }
        ViewKind::Toggle => {
            let label_expr = match node.prop("label") {
                Some(p) => Some(emit_string_prop(&ctx.emit, &p.value, env)?),
                None => None,
            };
            let bind_prop = node
                .prop("bind")
                .ok_or_else(|| CompileError::Internal("toggle node missing :bind".to_string()))?;
            let state_ident = match &bind_prop.value {
                PropValue::StateBind { name } => kotlin_ident(name),
                _ => {
                    return Err(CompileError::Internal(
                        "toggle :bind must be a state binding".to_string(),
                    ));
                }
            };
            let disabled_expr =
                emit_stateful_bool_prop(&ctx.emit, node, "disabled", env, false)?;
            let size = match node.prop("size") {
                Some(p) => emit_sp_prop(&ctx.emit, &p.value, env)?,
                None => "16.sp".to_string(),
            };
            let weight = kotlin_font_weight(prop_keyword(node, "weight").unwrap_or("regular"));
            let family = emit_font_family(node);
            let fg = emit_stateful_color_prop(
                &ctx.emit,
                node,
                "color",
                env,
                "RefinelTokens.defaultForeground",
            )?;
            let accent = if node_has_prop_or_state(node, "accent") {
                Some(emit_stateful_color_prop(
                    &ctx.emit,
                    node,
                    "accent",
                    env,
                    "RefinelTokens.defaultForeground",
                )?)
            } else {
                None
            };
            let on_change = build_compose_on_change_body(ctx, node, env, node_id)?;
            let modifier = build_leaf_modifier(
                ctx,
                node,
                env,
                is_root,
                test_tag,
                node_id,
                None,
                false,
                parent_stack,
                None,
            )?;
            let _ = writeln!(out, "{pad}Row(");
            let _ = writeln!(out, "{pad}    modifier = {modifier},");
            let _ = writeln!(
                out,
                "{pad}    verticalAlignment = Alignment.CenterVertically,"
            );
            let _ = writeln!(
                out,
                "{pad}    horizontalArrangement = Arrangement.spacedBy(10.dp),"
            );
            let _ = writeln!(out, "{pad}) {{");
            if !node.children.is_empty() {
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
                        child_scroll_v,
                        child_scroll_h,
                    )?;
                }
            } else if let Some(label) = label_expr {
                let _ = writeln!(
                    out,
                    "{pad}    BasicText(text = {label}, style = TextStyle(fontSize = {size}, fontWeight = {weight}, fontFamily = {family}, color = {fg}))"
                );
            }
            let change_stmt = match on_change {
                Some(c) => format!("{state_ident} = it; {c}"),
                None => format!("{state_ident} = it"),
            };
            let _ = writeln!(out, "{pad}    Switch(");
            let _ = writeln!(out, "{pad}        checked = {state_ident},");
            let _ = writeln!(out, "{pad}        onCheckedChange = {{ {change_stmt} }},");
            let _ = writeln!(out, "{pad}        enabled = !({disabled_expr}),");
            if let Some(acc) = accent {
                let _ = writeln!(
                    out,
                    "{pad}        colors = SwitchDefaults.colors(checkedTrackColor = {acc}),"
                );
            }
            let _ = writeln!(out, "{pad}    )");
            let _ = writeln!(out, "{pad}}}");
        }
        ViewKind::Checkbox => {
            let label_expr = match node.prop("label") {
                Some(p) => Some(emit_string_prop(&ctx.emit, &p.value, env)?),
                None => None,
            };
            let bind_prop = node.prop("bind").ok_or_else(|| {
                CompileError::Internal("checkbox node missing :bind".to_string())
            })?;
            let state_ident = match &bind_prop.value {
                PropValue::StateBind { name } => kotlin_ident(name),
                _ => {
                    return Err(CompileError::Internal(
                        "checkbox :bind must be a state binding".to_string(),
                    ));
                }
            };
            let disabled_expr =
                emit_stateful_bool_prop(&ctx.emit, node, "disabled", env, false)?;
            let size = match node.prop("size") {
                Some(p) => emit_sp_prop(&ctx.emit, &p.value, env)?,
                None => "16.sp".to_string(),
            };
            let weight = kotlin_font_weight(prop_keyword(node, "weight").unwrap_or("regular"));
            let family = emit_font_family(node);
            let fg = emit_stateful_color_prop(
                &ctx.emit,
                node,
                "color",
                env,
                "RefinelTokens.defaultForeground",
            )?;
            let accent = if node_has_prop_or_state(node, "accent") {
                Some(emit_stateful_color_prop(
                    &ctx.emit,
                    node,
                    "accent",
                    env,
                    "RefinelTokens.defaultForeground",
                )?)
            } else {
                None
            };
            let on_change = build_compose_on_change_body(ctx, node, env, node_id)?;
            let modifier = build_leaf_modifier(
                ctx,
                node,
                env,
                is_root,
                test_tag,
                node_id,
                None,
                false,
                parent_stack,
                None,
            )?;
            let change_stmt = match on_change {
                Some(c) => format!("{state_ident} = it; {c}"),
                None => format!("{state_ident} = it"),
            };
            let _ = writeln!(out, "{pad}Row(");
            let _ = writeln!(out, "{pad}    modifier = {modifier},");
            let _ = writeln!(
                out,
                "{pad}    verticalAlignment = Alignment.CenterVertically,"
            );
            let _ = writeln!(
                out,
                "{pad}    horizontalArrangement = Arrangement.spacedBy(8.dp),"
            );
            let _ = writeln!(out, "{pad}) {{");
            let _ = writeln!(out, "{pad}    Checkbox(");
            let _ = writeln!(out, "{pad}        checked = {state_ident},");
            let _ = writeln!(out, "{pad}        onCheckedChange = {{ {change_stmt} }},");
            let _ = writeln!(out, "{pad}        enabled = !({disabled_expr}),");
            if let Some(acc) = accent {
                let _ = writeln!(
                    out,
                    "{pad}        colors = CheckboxDefaults.colors(checkedColor = {acc}),"
                );
            }
            let _ = writeln!(out, "{pad}    )");
            if !node.children.is_empty() {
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
                        child_scroll_v,
                        child_scroll_h,
                    )?;
                }
            } else if let Some(label) = label_expr {
                let _ = writeln!(
                    out,
                    "{pad}    BasicText(text = {label}, style = TextStyle(fontSize = {size}, fontWeight = {weight}, fontFamily = {family}, color = {fg}))"
                );
            }
            let _ = writeln!(out, "{pad}}}");
        }
        ViewKind::Slider => {
            let bind_prop = node
                .prop("bind")
                .ok_or_else(|| CompileError::Internal("slider node missing :bind".to_string()))?;
            let (raw_name, state_ident) = match &bind_prop.value {
                PropValue::StateBind { name } => (name.as_str(), kotlin_ident(name)),
                _ => {
                    return Err(CompileError::Internal(
                        "slider :bind must be a state binding".to_string(),
                    ));
                }
            };
            let is_int = matches!(env.get(raw_name), Some(ValueType::Int));
            let min_expr = match node.prop("min") {
                Some(p) => emit_float_kt(&ctx.emit, &p.value, env)?,
                None => "0f".to_string(),
            };
            let max_expr = match node.prop("max") {
                Some(p) => emit_float_kt(&ctx.emit, &p.value, env)?,
                None => "100f".to_string(),
            };
            let step_expr = match node.prop("step") {
                Some(p) => Some(emit_float_kt(&ctx.emit, &p.value, env)?),
                None => None,
            };
            let disabled_expr =
                emit_stateful_bool_prop(&ctx.emit, node, "disabled", env, false)?;
            let accent = if node_has_prop_or_state(node, "accent") {
                Some(emit_stateful_color_prop(
                    &ctx.emit,
                    node,
                    "accent",
                    env,
                    "RefinelTokens.defaultForeground",
                )?)
            } else {
                None
            };
            let on_change = build_compose_on_change_body(ctx, node, env, node_id)?;
            let modifier = build_leaf_modifier(
                ctx,
                node,
                env,
                is_root,
                test_tag,
                node_id,
                None,
                false,
                parent_stack,
                None,
            )?;

            let _ = writeln!(out, "{pad}run {{");
            let _ = writeln!(out, "{pad}    val __sMin = {min_expr}");
            let _ = writeln!(out, "{pad}    val __sMax = {max_expr}");
            if let Some(step) = &step_expr {
                let _ = writeln!(out, "{pad}    val __sStep = {step}");
                let _ = writeln!(
                    out,
                    "{pad}    val __sSteps = if (__sStep > 0f) (((__sMax - __sMin) / __sStep).toInt() - 1).coerceAtLeast(0) else 0"
                );
            }
            let _ = writeln!(out, "{pad}    Slider(");
            let _ = writeln!(
                out,
                "{pad}        value = {state_ident}.toFloat().coerceIn(__sMin, __sMax),"
            );
            let _ = writeln!(out, "{pad}        onValueChange = {{ __raw ->");
            if step_expr.is_some() {
                let _ = writeln!(
                    out,
                    "{pad}            val __v = if (__sStep > 0f) (__sMin + kotlin.math.round((__raw - __sMin) / __sStep) * __sStep).coerceIn(__sMin, __sMax) else __raw.coerceIn(__sMin, __sMax)"
                );
            } else {
                let _ = writeln!(out, "{pad}            val __v = __raw.coerceIn(__sMin, __sMax)");
            }
            if is_int {
                let _ = writeln!(out, "{pad}            {state_ident} = kotlin.math.round(__v).toInt()");
            } else {
                let _ = writeln!(out, "{pad}            {state_ident} = __v.toDouble()");
            }
            if let Some(change) = on_change {
                let _ = writeln!(out, "{pad}            {change}");
            }
            let _ = writeln!(out, "{pad}        }},");
            let _ = writeln!(out, "{pad}        enabled = !({disabled_expr}),");
            let _ = writeln!(out, "{pad}        valueRange = __sMin..__sMax,");
            if step_expr.is_some() {
                let _ = writeln!(out, "{pad}        steps = __sSteps,");
            }
            if let Some(acc) = accent {
                let _ = writeln!(
                    out,
                    "{pad}        colors = SliderDefaults.colors(thumbColor = {acc}, activeTrackColor = {acc}),"
                );
            }
            let _ = writeln!(out, "{pad}        modifier = {modifier},");
            let _ = writeln!(out, "{pad}    )");
            let _ = writeln!(out, "{pad}}}");
        }
        ViewKind::Select => {
            let bind_prop = node
                .prop("bind")
                .ok_or_else(|| CompileError::Internal("select node missing :bind".to_string()))?;
            let state_ident = match &bind_prop.value {
                PropValue::StateBind { name } => kotlin_ident(name),
                _ => {
                    return Err(CompileError::Internal(
                        "select :bind must be a state binding".to_string(),
                    ));
                }
            };
            let option_nodes: Vec<&ViewNode> = node
                .children
                .iter()
                .filter(|c| c.kind == ViewKind::Option)
                .collect();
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
            let placeholder_expr = match node.prop("placeholder") {
                Some(p) => emit_string_prop(&ctx.emit, &p.value, env)?,
                None => "\"\"".to_string(),
            };
            let disabled_expr =
                emit_stateful_bool_prop(&ctx.emit, node, "disabled", env, false)?;
            let size = match node.prop("size") {
                Some(p) => emit_sp_prop(&ctx.emit, &p.value, env)?,
                None => "16.sp".to_string(),
            };
            let weight = kotlin_font_weight(prop_keyword(node, "weight").unwrap_or("regular"));
            let family = emit_font_family(node);
            let fg = emit_stateful_color_prop(
                &ctx.emit,
                node,
                "color",
                env,
                "RefinelTokens.defaultForeground",
            )?;
            let accent = if node_has_prop_or_state(node, "accent") {
                emit_stateful_color_prop(
                    &ctx.emit,
                    node,
                    "accent",
                    env,
                    "RefinelTokens.defaultForeground",
                )?
            } else {
                fg.clone()
            };
            let on_change = build_compose_on_change_body(ctx, node, env, node_id)?;
            let expanded_var = format!("__selExpanded_{}", kotlin_ident(node_id));
            let click_override = format!(
                ".clickable(enabled = !({disabled_expr})) {{ {expanded_var} = true }}"
            );
            let modifier = build_leaf_modifier(
                ctx,
                node,
                env,
                is_root,
                test_tag,
                node_id,
                Some("horizontal = 12.dp, vertical = 10.dp"),
                true,
                parent_stack,
                Some(&click_override),
            )?;
            let display_text_expr = if !option_nodes.is_empty() {
                let mut branches = Vec::new();
                for opt in &option_nodes {
                    if let Some(val_lit) = opt.prop("value").and_then(|p| match &p.value {
                        PropValue::Literal(LiteralValue::Str(s)) => Some(kotlin_string_literal(s)),
                        _ => None,
                    }) && let Some(lbl_p) = opt.prop("label")
                    {
                        let lbl_e = emit_string_prop(&ctx.emit, &lbl_p.value, env)?;
                        branches.push(format!("{val_lit} -> {lbl_e}"));
                    }
                }
                if branches.is_empty() {
                    format!("if ({state_ident}.isEmpty()) {placeholder_expr} else {state_ident}")
                } else {
                    format!(
                        "when ({state_ident}) {{ {}; else -> if ({state_ident}.isEmpty()) {placeholder_expr} else {state_ident} }}",
                        branches.join("; ")
                    )
                }
            } else {
                format!("if ({state_ident}.isEmpty()) {placeholder_expr} else {state_ident}")
            };
            let _ = writeln!(
                out,
                "{pad}var {expanded_var} by remember {{ mutableStateOf(false) }}"
            );
            let _ = writeln!(out, "{pad}Box(");
            let _ = writeln!(out, "{pad}    modifier = {modifier},");
            let _ = writeln!(out, "{pad}    contentAlignment = Alignment.CenterStart,");
            let _ = writeln!(out, "{pad}) {{");
            let _ = writeln!(out, "{pad}    BasicText(");
            let _ = writeln!(out, "{pad}        text = {display_text_expr},");
            let _ = writeln!(out, "{pad}        style = TextStyle(");
            let _ = writeln!(out, "{pad}            fontSize = {size},");
            let _ = writeln!(out, "{pad}            fontWeight = {weight},");
            let _ = writeln!(out, "{pad}            fontFamily = {family},");
            let _ = writeln!(
                out,
                "{pad}            color = if ({state_ident}.isEmpty()) {fg}.copy(alpha = 0.5f) else {fg},"
            );
            if let Some(align_kw) = prop_keyword(node, "align") {
                let text_align = kotlin_text_align(align_kw);
                let _ = writeln!(out, "{pad}            textAlign = {text_align},");
            }
            let _ = writeln!(out, "{pad}        ),");
            let _ = writeln!(out, "{pad}    )");
            let _ = writeln!(
                out,
                "{pad}    DropdownMenu(expanded = {expanded_var} && !({disabled_expr}), onDismissRequest = {{ {expanded_var} = false }}) {{"
            );
            if !option_nodes.is_empty() {
                for opt in &option_nodes {
                    let opt_val = match opt.prop("value").map(|p| &p.value) {
                        Some(PropValue::Literal(LiteralValue::Str(s))) => kotlin_string_literal(s),
                        _ => "\"\"".to_string(),
                    };
                    let opt_id = opt.id.as_deref().unwrap_or("");
                    let opt_tag = emit_test_tag_expr(opt_id, key_suffix);
                    let opt_dis = if node_has_prop_or_state(opt, "disabled") {
                        let d = emit_stateful_bool_prop(&ctx.emit, opt, "disabled", env, false)?;
                        format!("({disabled_expr}) || ({d})")
                    } else {
                        disabled_expr.clone()
                    };
                    let opt_size = match opt.prop("size") {
                        Some(p) => emit_sp_prop(&ctx.emit, &p.value, env)?,
                        None => size.clone(),
                    };
                    let opt_weight = match prop_keyword(opt, "weight") {
                        Some(kw) => kotlin_font_weight(kw),
                        None => weight,
                    };
                    let opt_family = if opt.prop("font").is_some() {
                        emit_font_family(opt)
                    } else {
                        family.clone()
                    };
                    let opt_fg = if node_has_prop_or_state(opt, "color") {
                        emit_stateful_color_prop(&ctx.emit, opt, "color", env, &fg)?
                    } else {
                        fg.clone()
                    };
                    let opt_accent = if node_has_prop_or_state(opt, "accent") {
                        emit_stateful_color_prop(&ctx.emit, opt, "accent", env, &accent)?
                    } else {
                        accent.clone()
                    };
                    let click_stmt = match &on_change {
                        Some(c) => format!("{state_ident} = {opt_val}; {expanded_var} = false; {c}"),
                        None => format!("{state_ident} = {opt_val}; {expanded_var} = false"),
                    };
                    let _ = writeln!(out, "{pad}        DropdownMenuItem(");
                    let _ = writeln!(out, "{pad}            enabled = !({opt_dis}),");
                    let _ = writeln!(
                        out,
                        "{pad}            modifier = Modifier.testTag({opt_tag}),"
                    );
                    if let Some(icon_name) = prop_icon(opt) {
                        let icon_call = compose_vector_icon_call(
                            icon_name,
                            "18.dp",
                            &format!("if ({state_ident} == {opt_val}) {opt_accent} else {opt_fg}"),
                        );
                        let _ = writeln!(
                            out,
                            "{pad}            leadingIcon = {{ {icon_call} }},",
                        );
                    }
                    let _ = writeln!(out, "{pad}            text = {{");
                    if !opt.children.is_empty() {
                        if opt.children.len() > 1 {
                            let _ = writeln!(
                                out,
                                "{pad}                Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {{"
                            );
                            for child in &opt.children {
                                emit_view_node(
                                    out,
                                    ctx,
                                    child,
                                    env,
                                    key_suffix,
                                    indent + 5,
                                    false,
                                    Some(ViewKind::HStack),
                                    child_scroll_v,
                                    child_scroll_h,
                                )?;
                            }
                            let _ = writeln!(out, "{pad}                }}");
                        } else {
                            emit_view_node(
                                out,
                                ctx,
                                &opt.children[0],
                                env,
                                key_suffix,
                                indent + 4,
                                false,
                                None,
                                child_scroll_v,
                                child_scroll_h,
                            )?;
                        }
                    } else {
                        let opt_label = match opt.prop("label") {
                            Some(p) => {
                                let raw = emit_string_prop(&ctx.emit, &p.value, env)?;
                                emit_compose_text_transform_expr_with_parent(&ctx.emit, opt, Some(node), env, raw)?
                            }
                            None => emit_compose_text_transform_expr_with_parent(&ctx.emit, opt, Some(node), env, opt_val.clone())?,
                        };
                        let _ = writeln!(
                            out,
                            "{pad}                BasicText(text = {opt_label}, style = TextStyle(fontSize = {opt_size}, fontWeight = if ({state_ident} == {opt_val}) FontWeight.SemiBold else {opt_weight}, fontFamily = {opt_family}, color = if ({state_ident} == {opt_val}) {opt_accent} else {opt_fg}))"
                        );
                    }
                    let _ = writeln!(out, "{pad}            }},");
                    let _ = writeln!(out, "{pad}            onClick = {{ {click_stmt} }},");
                    let _ = writeln!(out, "{pad}        )");
                }
            } else {
                let _ = writeln!(out, "{pad}        ({options_expr}).forEach {{ __opt ->");
                let click_stmt = match &on_change {
                    Some(c) => format!("{state_ident} = __opt; {expanded_var} = false; {c}"),
                    None => format!("{state_ident} = __opt; {expanded_var} = false"),
                };
                let _ = writeln!(
                    out,
                    "{pad}            DropdownMenuItem(text = {{ BasicText(text = __opt, style = TextStyle(fontSize = {size}, fontWeight = if (__opt == {state_ident}) FontWeight.SemiBold else {weight}, fontFamily = {family}, color = if (__opt == {state_ident}) {accent} else {fg})) }}, onClick = {{ {click_stmt} }})"
                );
                let _ = writeln!(out, "{pad}        }}");
            }
            let _ = writeln!(out, "{pad}    }}");
            let _ = writeln!(out, "{pad}}}");
        }
        ViewKind::DatePicker => {
            let bind_prop = node.prop("bind").ok_or_else(|| {
                CompileError::Internal("date-picker node missing :bind".to_string())
            })?;
            let state_ident = match &bind_prop.value {
                PropValue::StateBind { name } => kotlin_ident(name),
                _ => {
                    return Err(CompileError::Internal(
                        "date-picker :bind must be a state binding".to_string(),
                    ));
                }
            };
            let placeholder_expr = match node.prop("placeholder") {
                Some(p) => emit_string_prop(&ctx.emit, &p.value, env)?,
                None => "\"YYYY-MM-DD\"".to_string(),
            };
            let min_expr = match node.prop("min") {
                Some(p) => Some(emit_string_prop(&ctx.emit, &p.value, env)?),
                None => None,
            };
            let max_expr = match node.prop("max") {
                Some(p) => Some(emit_string_prop(&ctx.emit, &p.value, env)?),
                None => None,
            };
            let disabled_expr =
                emit_stateful_bool_prop(&ctx.emit, node, "disabled", env, false)?;
            let size = match node.prop("size") {
                Some(p) => emit_sp_prop(&ctx.emit, &p.value, env)?,
                None => "16.sp".to_string(),
            };
            let weight = kotlin_font_weight(prop_keyword(node, "weight").unwrap_or("regular"));
            let family = emit_font_family(node);
            let fg = emit_stateful_color_prop(
                &ctx.emit,
                node,
                "color",
                env,
                "RefinelTokens.defaultForeground",
            )?;
            let accent = if node_has_prop_or_state(node, "accent") {
                Some(emit_stateful_color_prop(
                    &ctx.emit,
                    node,
                    "accent",
                    env,
                    "RefinelTokens.defaultForeground",
                )?)
            } else {
                None
            };
            let on_change = build_compose_on_change_body(ctx, node, env, node_id)?;
            let open_var = format!("__dpOpen_{}", kotlin_ident(node_id));
            let click_override = format!(
                ".clickable(enabled = !({disabled_expr})) {{ {open_var} = true }}"
            );
            let modifier = build_leaf_modifier(
                ctx,
                node,
                env,
                is_root,
                test_tag,
                node_id,
                Some("horizontal = 12.dp, vertical = 10.dp"),
                true,
                parent_stack,
                Some(&click_override),
            )?;

            let _ = writeln!(
                out,
                "{pad}var {open_var} by remember {{ mutableStateOf(false) }}"
            );
            let _ = writeln!(out, "{pad}Box(");
            let _ = writeln!(out, "{pad}    modifier = {modifier},");
            let _ = writeln!(out, "{pad}    contentAlignment = Alignment.CenterStart,");
            let _ = writeln!(out, "{pad}) {{");
            let _ = writeln!(out, "{pad}    BasicText(");
            let _ = writeln!(
                out,
                "{pad}        text = if ({state_ident}.isEmpty()) {placeholder_expr} else {state_ident},"
            );
            let _ = writeln!(out, "{pad}        style = TextStyle(");
            let _ = writeln!(out, "{pad}            fontSize = {size},");
            let _ = writeln!(out, "{pad}            fontWeight = {weight},");
            let _ = writeln!(out, "{pad}            fontFamily = {family},");
            let _ = writeln!(
                out,
                "{pad}            color = if ({state_ident}.isEmpty()) {fg}.copy(alpha = 0.5f) else {fg},"
            );
            let _ = writeln!(out, "{pad}        ),");
            let _ = writeln!(out, "{pad}    )");
            let _ = writeln!(out, "{pad}}}");
            let _ = writeln!(out, "{pad}if ({open_var} && !({disabled_expr})) {{");
            let _ = writeln!(
                out,
                "{pad}    val __dpInitMillis = runCatching {{ if ({state_ident}.isNotEmpty()) LocalDate.parse({state_ident}).atStartOfDay(ZoneOffset.UTC).toInstant().toEpochMilli() else null }}.getOrNull()"
            );
            if min_expr.is_some() || max_expr.is_some() {
                if let Some(min_e) = &min_expr {
                    let _ = writeln!(
                        out,
                        "{pad}    val __dpMinMillis: Long? = runCatching {{ LocalDate.parse({min_e}).atStartOfDay(ZoneOffset.UTC).toInstant().toEpochMilli() }}.getOrNull()"
                    );
                } else {
                    let _ = writeln!(out, "{pad}    val __dpMinMillis: Long? = null");
                }
                if let Some(max_e) = &max_expr {
                    let _ = writeln!(
                        out,
                        "{pad}    val __dpMaxMillis: Long? = runCatching {{ LocalDate.parse({max_e}).atStartOfDay(ZoneOffset.UTC).toInstant().toEpochMilli() }}.getOrNull()"
                    );
                } else {
                    let _ = writeln!(out, "{pad}    val __dpMaxMillis: Long? = null");
                }
                let _ = writeln!(out, "{pad}    val __dpState = rememberDatePickerState(");
                let _ = writeln!(
                    out,
                    "{pad}        initialSelectedDateMillis = __dpInitMillis,"
                );
                let _ = writeln!(
                    out,
                    "{pad}        selectableDates = object : SelectableDates {{"
                );
                let _ = writeln!(
                    out,
                    "{pad}            override fun isSelectableDate(utcTimeMillis: Long): Boolean {{"
                );
                let _ = writeln!(
                    out,
                    "{pad}                if (__dpMinMillis != null && utcTimeMillis < __dpMinMillis) return false"
                );
                let _ = writeln!(
                    out,
                    "{pad}                if (__dpMaxMillis != null && utcTimeMillis > __dpMaxMillis) return false"
                );
                let _ = writeln!(out, "{pad}                return true");
                let _ = writeln!(out, "{pad}            }}");
                let _ = writeln!(
                    out,
                    "{pad}            override fun isSelectableYear(year: Int): Boolean {{"
                );
                let _ = writeln!(
                    out,
                    "{pad}                val minY = __dpMinMillis?.let {{ Instant.ofEpochMilli(it).atZone(ZoneOffset.UTC).year }}"
                );
                let _ = writeln!(
                    out,
                    "{pad}                val maxY = __dpMaxMillis?.let {{ Instant.ofEpochMilli(it).atZone(ZoneOffset.UTC).year }}"
                );
                let _ = writeln!(
                    out,
                    "{pad}                if (minY != null && year < minY) return false"
                );
                let _ = writeln!(
                    out,
                    "{pad}                if (maxY != null && year > maxY) return false"
                );
                let _ = writeln!(out, "{pad}                return true");
                let _ = writeln!(out, "{pad}            }}");
                let _ = writeln!(out, "{pad}        }},");
                let _ = writeln!(out, "{pad}    )");
            } else {
                let _ = writeln!(
                    out,
                    "{pad}    val __dpState = rememberDatePickerState(initialSelectedDateMillis = __dpInitMillis)"
                );
            }
            let _ = writeln!(out, "{pad}    DatePickerDialog(");
            let _ = writeln!(out, "{pad}        onDismissRequest = {{ {open_var} = false }},");
            let _ = writeln!(out, "{pad}        confirmButton = {{");
            let _ = writeln!(out, "{pad}            TextButton(onClick = {{");
            let _ = writeln!(
                out,
                "{pad}                __dpState.selectedDateMillis?.let {{ __millis ->"
            );
            let _ = writeln!(
                out,
                "{pad}                    {state_ident} = Instant.ofEpochMilli(__millis).atZone(ZoneOffset.UTC).toLocalDate().toString()"
            );
            if let Some(change) = on_change {
                let _ = writeln!(out, "{pad}                    {change}");
            }
            let _ = writeln!(out, "{pad}                }}");
            let _ = writeln!(out, "{pad}                {open_var} = false");
            let _ = writeln!(out, "{pad}            }}) {{ BasicText(text = \"OK\") }}");
            let _ = writeln!(out, "{pad}        }},");
            let _ = writeln!(out, "{pad}        dismissButton = {{");
            let _ = writeln!(
                out,
                "{pad}            TextButton(onClick = {{ {open_var} = false }}) {{ BasicText(text = \"Cancel\") }}"
            );
            let _ = writeln!(out, "{pad}        }},");
            let _ = writeln!(out, "{pad}    ) {{");
            if let Some(acc) = accent {
                let _ = writeln!(
                    out,
                    "{pad}        DatePicker(state = __dpState, colors = DatePickerDefaults.colors(selectedDayContainerColor = {acc}, todayDateBorderColor = {acc}))"
                );
            } else {
                let _ = writeln!(out, "{pad}        DatePicker(state = __dpState)");
            }
            let _ = writeln!(out, "{pad}    }}");
            let _ = writeln!(out, "{pad}}}");
        }
        ViewKind::Spinner => {
            let color = emit_stateful_color_prop(
                &ctx.emit,
                node,
                "color",
                env,
                "RefinelTokens.defaultForeground",
            )?;
            let mut modifier = build_leaf_modifier(
                ctx,
                node,
                env,
                is_root,
                test_tag,
                node_id,
                None,
                false,
                parent_stack,
                None,
            )?;
            if node_has_prop_or_state(node, "size") {
                let sz = emit_stateful_dp_prop(&ctx.emit, node, "size", env, "24.dp")?;
                let _ = write!(modifier, ".size({sz})");
            }
            let _ = writeln!(
                out,
                "{pad}CircularProgressIndicator(color = {color}, modifier = {modifier})"
            );
        }
        ViewKind::Divider => {
            let vertical = prop_keyword(node, "orientation") == Some("vertical");
            let thickness = match node.prop("thickness") {
                Some(p) => emit_dp_prop(&ctx.emit, &p.value, env)?,
                None => "1.dp".to_string(),
            };
            let color = emit_stateful_color_prop(
                &ctx.emit,
                node,
                "color",
                env,
                "RefinelTokens.defaultForeground.copy(alpha = 0.2f)",
            )?;
            let mut modifier = String::from("Modifier");
            if let Some(w) = emit_flex_weight_modifier(&ctx.emit, node, env, parent_stack)? {
                modifier.push_str(&w);
            }
            append_compose_margin(&mut modifier, &ctx.emit, node, env)?;
            append_size_modifiers(&mut modifier, &ctx.emit, node, env, is_root, parent_stack)?;
            if vertical {
                if node.prop("height").is_none() {
                    modifier.push_str(".fillMaxHeight()");
                }
                if node.prop("width").is_none() {
                    let _ = write!(modifier, ".width({thickness})");
                }
            } else {
                if node.prop("width").is_none() {
                    modifier.push_str(".fillMaxWidth()");
                }
                if node.prop("height").is_none() {
                    let _ = write!(modifier, ".height({thickness})");
                }
            }
            let _ = write!(modifier, ".background({color})");
            append_z_index_modifier(&mut modifier, &ctx.emit, node, env)?;
            append_visual_effects_modifiers(&mut modifier, &ctx.emit, node, env)?;
            if let Some(anim) = compose_animation_modifier(node, &ctx.emit) {
                modifier.push_str(&anim);
            }
            append_a11y_modifiers(&mut modifier, &ctx.emit, node, env)?;
            let _ = write!(modifier, ".testTag({test_tag})");
            let _ = writeln!(out, "{pad}Box(modifier = {modifier})");
        }
        ViewKind::Spacer => {
            let mut modifier = String::from("Modifier");
            if let Some(w) = emit_flex_weight_modifier(&ctx.emit, node, env, parent_stack)? {
                modifier.push_str(&w);
            }
            let has_explicit_size = node.prop("width").is_some() || node.prop("height").is_some();
            if has_explicit_size {
                append_size_modifiers(&mut modifier, &ctx.emit, node, env, false, parent_stack)?;
            } else if node.prop("flex").is_none()
                && matches!(parent_stack, Some(ViewKind::HStack | ViewKind::VStack))
            {
                modifier.push_str(".weight(1f)");
            }
            let _ = writeln!(out, "{pad}Spacer(modifier = {modifier})");
        }
        ViewKind::Progress => {
            let val_prop = node.prop("value").ok_or_else(|| {
                CompileError::Internal("progress node missing :value".to_string())
            })?;
            let val_expr = emit_float_kt(&ctx.emit, &val_prop.value, env)?;
            let max_expr = match node.prop("max") {
                Some(p) => emit_float_kt(&ctx.emit, &p.value, env)?,
                None => "1f".to_string(),
            };
            let color = emit_stateful_color_prop(
                &ctx.emit,
                node,
                "color",
                env,
                "RefinelTokens.defaultForeground",
            )?;
            let modifier = build_leaf_modifier(
                ctx,
                node,
                env,
                is_root,
                test_tag,
                node_id,
                None,
                false,
                parent_stack,
                None,
            )?;
            let _ = writeln!(out, "{pad}LinearProgressIndicator(");
            let _ = writeln!(
                out,
                "{pad}    progress = {{ (({val_expr}) / ({max_expr}).coerceAtLeast(0.0001f)).coerceIn(0f, 1f) }},"
            );
            let _ = writeln!(out, "{pad}    color = {color},");
            let _ = writeln!(out, "{pad}    modifier = {modifier},");
            let _ = writeln!(out, "{pad})");
        }
        ViewKind::Segmented => {
            let bind_prop = node.prop("bind").ok_or_else(|| {
                CompileError::Internal("segmented node missing :bind".to_string())
            })?;
            let state_ident = match &bind_prop.value {
                PropValue::StateBind { name } => kotlin_ident(name),
                _ => {
                    return Err(CompileError::Internal(
                        "segmented :bind must be a state binding".to_string(),
                    ));
                }
            };
            let option_nodes: Vec<&ViewNode> = node
                .children
                .iter()
                .filter(|c| c.kind == ViewKind::Option)
                .collect();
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
            let disabled_expr =
                emit_stateful_bool_prop(&ctx.emit, node, "disabled", env, false)?;
            let size = match node.prop("size") {
                Some(p) => emit_sp_prop(&ctx.emit, &p.value, env)?,
                None => "14.sp".to_string(),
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
            let has_accent = node_has_prop_or_state(node, "accent");
            let has_color = node_has_prop_or_state(node, "color");
            let accent = if has_accent {
                Some(emit_stateful_color_prop(
                    &ctx.emit,
                    node,
                    "accent",
                    env,
                    "RefinelTokens.defaultForeground",
                )?)
            } else {
                None
            };
            let on_change = build_compose_on_change_body(ctx, node, env, node_id)?;
            let modifier = build_leaf_modifier(
                ctx,
                node,
                env,
                is_root,
                test_tag,
                node_id,
                None,
                false,
                parent_stack,
                None,
            )?;
            if !option_nodes.is_empty() {
                let count = option_nodes.len();
                let _ = writeln!(out, "{pad}SingleChoiceSegmentedButtonRow(modifier = {modifier}) {{");
                for (i, opt) in option_nodes.iter().enumerate() {
                    let opt_val = match opt.prop("value").map(|p| &p.value) {
                        Some(PropValue::Literal(LiteralValue::Str(s))) => kotlin_string_literal(s),
                        _ => "\"\"".to_string(),
                    };
                    let opt_id = opt.id.as_deref().unwrap_or("");
                    let opt_tag = emit_test_tag_expr(opt_id, key_suffix);
                    let opt_dis = if node_has_prop_or_state(opt, "disabled") {
                        let d = emit_stateful_bool_prop(&ctx.emit, opt, "disabled", env, false)?;
                        format!("({disabled_expr}) || ({d})")
                    } else {
                        disabled_expr.clone()
                    };
                    let opt_fg = if node_has_prop_or_state(opt, "color") {
                        emit_stateful_color_prop(&ctx.emit, opt, "color", env, &fg)?
                    } else {
                        fg.clone()
                    };
                    let opt_has_color = has_color || node_has_prop_or_state(opt, "color");
                    let opt_accent = if node_has_prop_or_state(opt, "accent") {
                        Some(emit_stateful_color_prop(
                            &ctx.emit,
                            opt,
                            "accent",
                            env,
                            accent.as_deref().unwrap_or("RefinelTokens.defaultForeground"),
                        )?)
                    } else {
                        accent.clone()
                    };
                    let opt_size = match opt.prop("size") {
                        Some(p) => emit_sp_prop(&ctx.emit, &p.value, env)?,
                        None => size.clone(),
                    };
                    let opt_weight = match prop_keyword(opt, "weight") {
                        Some(kw) => kotlin_font_weight(kw),
                        None => weight,
                    };
                    let opt_family = if opt.prop("font").is_some() {
                        emit_font_family(opt)
                    } else {
                        family.clone()
                    };
                    let click_stmt = match &on_change {
                        Some(c) => format!("if (!({opt_dis})) {{ {state_ident} = {opt_val}; {c} }}"),
                        None => format!("if (!({opt_dis})) {{ {state_ident} = {opt_val} }}"),
                    };
                    let _ = writeln!(out, "{pad}    SegmentedButton(");
                    let _ = writeln!(out, "{pad}        selected = {state_ident} == {opt_val},");
                    let _ = writeln!(out, "{pad}        onClick = {{ {click_stmt} }},");
                    let _ = writeln!(out, "{pad}        enabled = !({opt_dis}),");
                    let _ = writeln!(
                        out,
                        "{pad}        shape = SegmentedButtonDefaults.itemShape(index = {i}, count = {count}),"
                    );
                    let _ = writeln!(
                        out,
                        "{pad}        modifier = Modifier.testTag({opt_tag}),"
                    );
                    if opt_accent.is_some() || opt_has_color {
                        let mut color_args = Vec::new();
                        if let Some(acc) = &opt_accent {
                            color_args.push(format!("activeContainerColor = {acc}"));
                        }
                        if opt_has_color {
                            color_args.push(format!("inactiveContentColor = {opt_fg}"));
                        }
                        let _ = writeln!(
                            out,
                            "{pad}        colors = SegmentedButtonDefaults.colors({}),",
                            color_args.join(", ")
                        );
                    }
                    let _ = writeln!(out, "{pad}    ) {{");
                    if !opt.children.is_empty() {
                        if opt.children.len() > 1 {
                            let _ = writeln!(
                                out,
                                "{pad}        Row(horizontalArrangement = Arrangement.spacedBy(4.dp), verticalAlignment = Alignment.CenterVertically) {{"
                            );
                            for child in &opt.children {
                                emit_view_node(
                                    out,
                                    ctx,
                                    child,
                                    env,
                                    key_suffix,
                                    indent + 3,
                                    false,
                                    Some(ViewKind::HStack),
                                    child_scroll_v,
                                    child_scroll_h,
                                )?;
                            }
                            let _ = writeln!(out, "{pad}        }}");
                        } else {
                            emit_view_node(
                                out,
                                ctx,
                                &opt.children[0],
                                env,
                                key_suffix,
                                indent + 2,
                                false,
                                None,
                                child_scroll_v,
                                child_scroll_h,
                            )?;
                        }
                    } else {
                        let opt_label = match opt.prop("label") {
                            Some(p) => {
                                let raw = emit_string_prop(&ctx.emit, &p.value, env)?;
                                Some(emit_compose_text_transform_expr_with_parent(&ctx.emit, opt, Some(node), env, raw)?)
                            }
                            None => None,
                        };
                        match (prop_icon(opt), opt_label) {
                            (Some(icon_name), Some(lbl)) => {
                                let icon_call = compose_vector_icon_call(icon_name, "16.dp", &opt_fg);
                                let _ = writeln!(
                                    out,
                                    "{pad}        Row(horizontalArrangement = Arrangement.spacedBy(4.dp), verticalAlignment = Alignment.CenterVertically) {{"
                                );
                                let _ = writeln!(out, "{pad}            {icon_call}");
                                let _ = writeln!(
                                    out,
                                    "{pad}            BasicText(text = {lbl}, style = TextStyle(fontSize = {opt_size}, fontWeight = {opt_weight}, fontFamily = {opt_family}, color = {opt_fg}))"
                                );
                                let _ = writeln!(out, "{pad}        }}");
                            }
                            (Some(icon_name), None) => {
                                let icon_call = compose_vector_icon_call(icon_name, "16.dp", &opt_fg);
                                let _ = writeln!(out, "{pad}        {icon_call}");
                            }
                            (None, Some(lbl)) => {
                                let _ = writeln!(
                                    out,
                                    "{pad}        BasicText(text = {lbl}, style = TextStyle(fontSize = {opt_size}, fontWeight = {opt_weight}, fontFamily = {opt_family}, color = {opt_fg}))"
                                );
                            }
                            (None, None) => {
                                let transformed_val = emit_compose_text_transform_expr_with_parent(&ctx.emit, opt, Some(node), env, opt_val.clone())?;
                                let _ = writeln!(
                                    out,
                                    "{pad}        BasicText(text = {transformed_val}, style = TextStyle(fontSize = {opt_size}, fontWeight = {opt_weight}, fontFamily = {opt_family}, color = {opt_fg}))"
                                );
                            }
                        }
                    }
                    let _ = writeln!(out, "{pad}    }}");
                }
                let _ = writeln!(out, "{pad}}}");
            } else {
                let click_stmt = match on_change {
                    Some(c) => format!("if (!({disabled_expr})) {{ {state_ident} = __segOpt; {c} }}"),
                    None => format!("if (!({disabled_expr})) {{ {state_ident} = __segOpt }}"),
                };
                let _ = writeln!(out, "{pad}({options_expr}).let {{ __segOptions ->");
                let _ = writeln!(out, "{pad}    if (__segOptions.isNotEmpty()) {{");
                let _ = writeln!(
                    out,
                    "{pad}        SingleChoiceSegmentedButtonRow(modifier = {modifier}) {{"
                );
                let _ = writeln!(
                    out,
                    "{pad}            __segOptions.forEachIndexed {{ __segIdx, __segOpt ->"
                );
                let _ = writeln!(out, "{pad}                SegmentedButton(");
                let _ = writeln!(out, "{pad}                    selected = {state_ident} == __segOpt,");
                let _ = writeln!(out, "{pad}                    onClick = {{ {click_stmt} }},");
                let _ = writeln!(out, "{pad}                    enabled = !({disabled_expr}),");
                let _ = writeln!(
                    out,
                    "{pad}                    shape = SegmentedButtonDefaults.itemShape(index = __segIdx, count = __segOptions.size),"
                );
                if has_accent || has_color {
                    let mut color_args = Vec::new();
                    if let Some(acc) = &accent {
                        color_args.push(format!("activeContainerColor = {acc}"));
                    }
                    if has_color {
                        color_args.push(format!("inactiveContentColor = {fg}"));
                    }
                    let _ = writeln!(
                        out,
                        "{pad}                    colors = SegmentedButtonDefaults.colors({}),",
                        color_args.join(", ")
                    );
                }
                let _ = writeln!(out, "{pad}                ) {{");
                let _ = writeln!(
                    out,
                    "{pad}                    BasicText(text = __segOpt, style = TextStyle(color = {fg}))"
                );
                let _ = writeln!(out, "{pad}                }}");
                let _ = writeln!(out, "{pad}            }}");
                let _ = writeln!(out, "{pad}        }}");
                let _ = writeln!(out, "{pad}    }}");
                let _ = writeln!(out, "{pad}}}");
            }
        }
        ViewKind::Stepper => {
            let bind_prop = node
                .prop("bind")
                .ok_or_else(|| CompileError::Internal("stepper node missing :bind".to_string()))?;
            let (raw_name, state_ident) = match &bind_prop.value {
                PropValue::StateBind { name } => (name.as_str(), kotlin_ident(name)),
                _ => {
                    return Err(CompileError::Internal(
                        "stepper :bind must be a state binding".to_string(),
                    ));
                }
            };
            let is_int = matches!(env.get(raw_name), Some(ValueType::Int));
            let label_expr = match node.prop("label") {
                Some(p) => Some(emit_string_prop(&ctx.emit, &p.value, env)?),
                None => None,
            };
            let emit_step_bound = |prop_name: &str, default_int: &str, default_float: &str| -> Result<String, CompileError> {
                match node.prop(prop_name) {
                    Some(p) => {
                        if is_int {
                            match &p.value {
                                PropValue::Literal(LiteralValue::Int(i)) => Ok(i.to_string()),
                                PropValue::Expr { expr, .. } => {
                                    let c = emit_expr_coerced(expr, env, Some(&ValueType::Int), &ctx.emit)?;
                                    Ok(format!("({c}).toInt()"))
                                }
                                _ => Ok(default_int.to_string()),
                            }
                        } else {
                            match &p.value {
                                PropValue::Literal(LiteralValue::Int(i)) => Ok(format!("{i}.0")),
                                PropValue::Literal(LiteralValue::Float(f)) => Ok(format_kotlin_float(*f)),
                                PropValue::Expr { expr, .. } => {
                                    emit_expr_coerced(expr, env, Some(&ValueType::Float), &ctx.emit)
                                }
                                _ => Ok(default_float.to_string()),
                            }
                        }
                    }
                    None => Ok(if is_int { default_int } else { default_float }.to_string()),
                }
            };
            let min_expr = emit_step_bound("min", "0", "0.0")?;
            let max_expr = emit_step_bound("max", "100", "100.0")?;
            let step_raw = emit_step_bound("step", "1", "1.0")?;
            let step_expr = if is_int {
                format!("({step_raw}).coerceAtLeast(1)")
            } else {
                format!("({step_raw}).coerceAtLeast(0.0001)")
            };
            let disabled_expr =
                emit_stateful_bool_prop(&ctx.emit, node, "disabled", env, false)?;
            let size = match node.prop("size") {
                Some(p) => emit_sp_prop(&ctx.emit, &p.value, env)?,
                None => "16.sp".to_string(),
            };
            let weight = kotlin_font_weight(prop_keyword(node, "weight").unwrap_or("regular"));
            let family = emit_font_family(node);
            let fg = emit_stateful_color_prop(
                &ctx.emit,
                node,
                "color",
                env,
                "RefinelTokens.defaultForeground",
            )?;
            let accent = if node_has_prop_or_state(node, "accent") {
                emit_stateful_color_prop(
                    &ctx.emit,
                    node,
                    "accent",
                    env,
                    "RefinelTokens.defaultForeground",
                )?
            } else {
                fg.clone()
            };
            let on_change = build_compose_on_change_body(ctx, node, env, node_id)?;
            let modifier = build_leaf_modifier(
                ctx,
                node,
                env,
                is_root,
                test_tag,
                node_id,
                None,
                false,
                parent_stack,
                None,
            )?;
            let dec_stmt = match &on_change {
                Some(c) => format!(
                    "val __next = ({state_ident} - __stepDelta).coerceIn(__stepMin, __stepMax); if (__next != {state_ident}) {{ {state_ident} = __next; {c} }}"
                ),
                None => format!(
                    "val __next = ({state_ident} - __stepDelta).coerceIn(__stepMin, __stepMax); if (__next != {state_ident}) {{ {state_ident} = __next }}"
                ),
            };
            let inc_stmt = match &on_change {
                Some(c) => format!(
                    "val __next = ({state_ident} + __stepDelta).coerceIn(__stepMin, __stepMax); if (__next != {state_ident}) {{ {state_ident} = __next; {c} }}"
                ),
                None => format!(
                    "val __next = ({state_ident} + __stepDelta).coerceIn(__stepMin, __stepMax); if (__next != {state_ident}) {{ {state_ident} = __next }}"
                ),
            };

            let _ = writeln!(out, "{pad}Row(");
            let _ = writeln!(out, "{pad}    modifier = {modifier},");
            let _ = writeln!(
                out,
                "{pad}    verticalAlignment = Alignment.CenterVertically,"
            );
            let _ = writeln!(
                out,
                "{pad}    horizontalArrangement = Arrangement.spacedBy(10.dp),"
            );
            let _ = writeln!(out, "{pad}) {{");
            let _ = writeln!(out, "{pad}    val __stepMin = {min_expr}");
            let _ = writeln!(out, "{pad}    val __stepMax = {max_expr}");
            let _ = writeln!(out, "{pad}    val __stepDelta = {step_expr}");
            let _ = writeln!(out, "{pad}    val __stepDisabled = {disabled_expr}");
            if !node.children.is_empty() {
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
                        child_scroll_v,
                        child_scroll_h,
                    )?;
                }
            } else if let Some(label) = label_expr {
                let _ = writeln!(
                    out,
                    "{pad}    BasicText(text = {label}, style = TextStyle(fontSize = {size}, fontWeight = {weight}, fontFamily = {family}, color = {fg}))"
                );
            }
            let _ = writeln!(out, "{pad}    Box(");
            let _ = writeln!(
                out,
                "{pad}        modifier = Modifier.clip(RoundedCornerShape(6.dp)).background(({accent}).copy(alpha = if (!__stepDisabled && {state_ident} > __stepMin) 0.14f else 0.05f)).clickable(enabled = !__stepDisabled && {state_ident} > __stepMin) {{ {dec_stmt} }}.padding(horizontal = 12.dp, vertical = 6.dp),"
            );
            let _ = writeln!(out, "{pad}        contentAlignment = Alignment.Center,");
            let _ = writeln!(out, "{pad}    ) {{");
            let _ = writeln!(
                out,
                "{pad}        BasicText(text = \"-\", style = TextStyle(fontSize = {size}, fontWeight = FontWeight.Medium, fontFamily = {family}, color = {accent}))"
            );
            let _ = writeln!(out, "{pad}    }}");
            let _ = writeln!(
                out,
                "{pad}    BasicText(text = {state_ident}.toString(), style = TextStyle(fontSize = {size}, fontWeight = {weight}, fontFamily = {family}, color = {fg}))"
            );
            let _ = writeln!(out, "{pad}    Box(");
            let _ = writeln!(
                out,
                "{pad}        modifier = Modifier.clip(RoundedCornerShape(6.dp)).background(({accent}).copy(alpha = if (!__stepDisabled && {state_ident} < __stepMax) 0.14f else 0.05f)).clickable(enabled = !__stepDisabled && {state_ident} < __stepMax) {{ {inc_stmt} }}.padding(horizontal = 12.dp, vertical = 6.dp),"
            );
            let _ = writeln!(out, "{pad}        contentAlignment = Alignment.Center,");
            let _ = writeln!(out, "{pad}    ) {{");
            let _ = writeln!(
                out,
                "{pad}        BasicText(text = \"+\", style = TextStyle(fontSize = {size}, fontWeight = FontWeight.Medium, fontFamily = {family}, color = {accent}))"
            );
            let _ = writeln!(out, "{pad}    }}");
            let _ = writeln!(out, "{pad}}}");
        }
        ViewKind::Alert => {
            emit_alert_node(out, ctx, node, env, key_suffix, indent)?;
        }
        ViewKind::Sheet
        | ViewKind::Dialog
        | ViewKind::Tab
        | ViewKind::Option
        | ViewKind::DisclosureHeader => {
            // Sheet and Dialog are hoisted to screen root; Tab, Option, and DisclosureHeader are emitted by their parents.
        }
        ViewKind::Tabs => {
            let bind_prop = node
                .prop("bind")
                .ok_or_else(|| CompileError::Internal("tabs node missing :bind".to_string()))?;
            let state_ident = match &bind_prop.value {
                PropValue::StateBind { name } => kotlin_ident(name),
                _ => {
                    return Err(CompileError::Internal(
                        "tabs :bind must be a state binding".to_string(),
                    ));
                }
            };
            let is_bottom = prop_keyword(node, "position") == Some("bottom");
            let fg = emit_stateful_color_prop(
                &ctx.emit,
                node,
                "color",
                env,
                "RefinelTokens.defaultForeground",
            )?;
            let parent_has_accent = node_has_prop_or_state(node, "accent");
            let any_tab_has_accent = parent_has_accent
                || node
                    .children
                    .iter()
                    .any(|c| c.kind == ViewKind::Tab && node_has_prop_or_state(c, "accent"));
            let accent = if parent_has_accent {
                emit_stateful_color_prop(
                    &ctx.emit,
                    node,
                    "accent",
                    env,
                    "RefinelTokens.defaultAccent",
                )?
            } else {
                "RefinelTokens.defaultAccent".to_string()
            };
            let size = match node.prop("size") {
                Some(p) => emit_sp_prop(&ctx.emit, &p.value, env)?,
                None => if is_bottom { "11.sp" } else { "14.sp" }.to_string(),
            };
            let weight = kotlin_font_weight(prop_keyword(node, "weight").unwrap_or("medium"));
            let family = emit_font_family(node);
            let on_change = build_compose_on_change_body(ctx, node, env, node_id)?;
            let modifier = build_container_modifier(
                ctx,
                node,
                env,
                is_root,
                test_tag,
                node_id,
                parent_stack,
                true,
            )?;

            let tab_nodes: Vec<&ViewNode> = node
                .children
                .iter()
                .filter(|c| c.kind == ViewKind::Tab)
                .collect();
            let lid = ctx.emit.next_local_id();
            let vals_var = format!("__tabValues_{lid}");
            let dis_var = format!("__tabDisabled_{lid}");
            let matched_var = format!("__tabMatched_{lid}");
            let active_var = format!("__tabActiveIdx_{lid}");

            let mut tab_value_lits = Vec::with_capacity(tab_nodes.len());
            let mut tab_dis_exprs = Vec::with_capacity(tab_nodes.len());
            let mut tab_accent_exprs = Vec::with_capacity(tab_nodes.len());
            for tab in &tab_nodes {
                let val_lit = match tab.prop("value").map(|p| &p.value) {
                    Some(PropValue::Literal(LiteralValue::Str(s))) => kotlin_string_literal(s),
                    _ => "\"\"".to_string(),
                };
                let dis_e = emit_stateful_bool_prop(&ctx.emit, tab, "disabled", env, false)?;
                let tab_acc = if node_has_prop_or_state(tab, "accent") {
                    emit_stateful_color_prop(&ctx.emit, tab, "accent", env, &accent)?
                } else {
                    accent.clone()
                };
                tab_value_lits.push(val_lit);
                tab_dis_exprs.push(dis_e);
                tab_accent_exprs.push(tab_acc);
            }

            let _ = writeln!(out, "{pad}Column(modifier = {modifier}) {{");
            let _ = writeln!(
                out,
                "{pad}    val {vals_var} = listOf({})",
                tab_value_lits.join(", ")
            );
            let _ = writeln!(
                out,
                "{pad}    val {dis_var} = listOf({})",
                tab_dis_exprs.join(", ")
            );
            let _ = writeln!(
                out,
                "{pad}    val {matched_var} = {vals_var}.indexOf({state_ident})"
            );
            let _ = writeln!(
                out,
                "{pad}    val {active_var} = (if ({matched_var} >= 0) {matched_var} else {dis_var}.indexOfFirst {{ !it }}.let {{ if (it >= 0) it else 0 }}).coerceIn(0, {vals_var}.lastIndex.coerceAtLeast(0))"
            );

            let emit_tab_body = |out: &mut String, body_indent: usize, fill_size: bool| -> Result<(), CompileError> {
                let bpad = "    ".repeat(body_indent);
                let col_mod = if fill_size {
                    "Modifier.fillMaxSize()"
                } else {
                    "Modifier.fillMaxWidth()"
                };
                let _ = writeln!(out, "{bpad}when ({active_var}) {{");
                for (i, tab) in tab_nodes.iter().enumerate() {
                    let _ = writeln!(out, "{bpad}    {i} -> {{");
                    let _ = writeln!(out, "{bpad}        Column(modifier = {col_mod}) {{");
                    for child in &tab.children {
                        if matches!(
                            child.kind,
                            ViewKind::Alert | ViewKind::Sheet | ViewKind::Dialog
                        ) {
                            continue;
                        }
                        emit_view_node(
                            out,
                            ctx,
                            child,
                            env,
                            key_suffix,
                            body_indent + 3,
                            false,
                            Some(ViewKind::VStack),
                            child_scroll_v,
                            child_scroll_h,
                        )?;
                    }
                    let _ = writeln!(out, "{bpad}        }}");
                    let _ = writeln!(out, "{bpad}    }}");
                }
                let _ = writeln!(out, "{bpad}}}");
                Ok(())
            };

            if !is_bottom {
                // Material3 TabRow + Tab (:position :top)
                let _ = writeln!(out, "{pad}    if ({vals_var}.isNotEmpty()) {{");
                let _ = writeln!(out, "{pad}        TabRow(");
                let _ = writeln!(out, "{pad}            selectedTabIndex = {active_var},");
                if node_has_prop_or_state(node, "bg") {
                    let bg_expr = emit_stateful_color_prop(
                        &ctx.emit,
                        node,
                        "bg",
                        env,
                        "RefinelTokens.defaultSurface",
                    )?;
                    let _ = writeln!(out, "{pad}            containerColor = {bg_expr},");
                }
                if any_tab_has_accent {
                    let active_acc_expr = if tab_accent_exprs.len() == 1 {
                        tab_accent_exprs[0].clone()
                    } else {
                        let mut branches = Vec::with_capacity(tab_accent_exprs.len());
                        for (i, a) in tab_accent_exprs.iter().enumerate() {
                            branches.push(format!("{i} -> {a}"));
                        }
                        format!("when ({active_var}) {{ {}; else -> {accent} }}", branches.join("; "))
                    };
                    let _ = writeln!(
                        out,
                        "{pad}            indicator = {{ __tabPositions -> if ({active_var} < __tabPositions.size) {{ TabRowDefaults.SecondaryIndicator(modifier = Modifier.tabIndicatorOffset(__tabPositions[{active_var}]), color = {active_acc_expr}) }} }},"
                    );
                }
                let _ = writeln!(out, "{pad}        ) {{");
                for (i, tab) in tab_nodes.iter().enumerate() {
                    let tab_id = tab.id.as_deref().unwrap_or("");
                    let tab_tag = emit_test_tag_expr(tab_id, key_suffix);
                    let label_expr = match tab.prop("label") {
                        Some(p) => Some(emit_string_prop(&ctx.emit, &p.value, env)?),
                        None => None,
                    };
                    let tab_size = match tab.prop("size") {
                        Some(p) => emit_sp_prop(&ctx.emit, &p.value, env)?,
                        None => size.clone(),
                    };
                    let tab_weight = match prop_keyword(tab, "weight") {
                        Some(kw) => kotlin_font_weight(kw),
                        None => weight,
                    };
                    let tab_family = if tab.prop("font").is_some() {
                        emit_font_family(tab)
                    } else {
                        family.clone()
                    };
                    let tab_fg = if node_has_prop_or_state(tab, "color") {
                        emit_stateful_color_prop(&ctx.emit, tab, "color", env, &fg)?
                    } else {
                        fg.clone()
                    };
                    let tab_acc = &tab_accent_exprs[i];
                    let val_lit = &tab_value_lits[i];
                    let click_body = match &on_change {
                        Some(c) => format!("{state_ident} = {val_lit}; {c}"),
                        None => format!("{state_ident} = {val_lit}"),
                    };
                    let tint_expr = format!(
                        "if ({dis_var}[{i}]) ({tab_fg}).copy(alpha = 0.35f) else if ({active_var} == {i}) {tab_acc} else ({tab_fg}).copy(alpha = 0.65f)"
                    );
                    let _ = writeln!(out, "{pad}            Tab(");
                    let _ = writeln!(out, "{pad}                selected = {active_var} == {i},");
                    let _ = writeln!(out, "{pad}                onClick = {{ {click_body} }},");
                    let _ = writeln!(out, "{pad}                enabled = !({dis_var}[{i}]),");
                    let _ = writeln!(out, "{pad}                selectedContentColor = {tab_acc},");
                    let _ = writeln!(
                        out,
                        "{pad}                unselectedContentColor = ({tab_fg}).copy(alpha = 0.65f),"
                    );
                    let _ = writeln!(
                        out,
                        "{pad}                modifier = Modifier.testTag({tab_tag}),"
                    );
                    if let Some(label) = label_expr {
                        let transformed = emit_compose_text_transform_expr(&ctx.emit, tab, env, label)?;
                        let _ = writeln!(
                            out,
                            "{pad}                text = {{ BasicText(text = {transformed}, style = TextStyle(fontSize = {tab_size}, fontWeight = {tab_weight}, fontFamily = {tab_family}, color = {tint_expr})) }},"
                        );
                    }
                    if let Some(icon_name) = prop_icon(tab) {
                        let icon_call = compose_vector_icon_call(icon_name, "18.dp", &tint_expr);
                        let _ = writeln!(
                            out,
                            "{pad}                icon = {{ {icon_call} }},",
                        );
                    }
                    let _ = writeln!(out, "{pad}            )");
                }
                let _ = writeln!(out, "{pad}        }}");
                let _ = writeln!(out, "{pad}    }}");
                emit_tab_body(out, indent + 1, false)?;
            } else {
                // Material3 NavigationBar + NavigationBarItem (:position :bottom)
                let _ = writeln!(
                    out,
                    "{pad}    Box(modifier = Modifier.weight(1f).fillMaxWidth(), contentAlignment = Alignment.TopStart) {{"
                );
                emit_tab_body(out, indent + 2, true)?;
                let _ = writeln!(out, "{pad}    }}");
                let _ = writeln!(out, "{pad}    if ({vals_var}.isNotEmpty()) {{");
                if node_has_prop_or_state(node, "bg") {
                    let bg_expr = emit_stateful_color_prop(
                        &ctx.emit,
                        node,
                        "bg",
                        env,
                        "RefinelTokens.defaultSurface",
                    )?;
                    let _ = writeln!(out, "{pad}        NavigationBar(containerColor = {bg_expr}) {{");
                } else {
                    let _ = writeln!(out, "{pad}        NavigationBar {{");
                }
                for (i, tab) in tab_nodes.iter().enumerate() {
                    let tab_id = tab.id.as_deref().unwrap_or("");
                    let tab_tag = emit_test_tag_expr(tab_id, key_suffix);
                    let label_expr = match tab.prop("label") {
                        Some(p) => Some(emit_string_prop(&ctx.emit, &p.value, env)?),
                        None => None,
                    };
                    let tab_size = match tab.prop("size") {
                        Some(p) => emit_sp_prop(&ctx.emit, &p.value, env)?,
                        None => size.clone(),
                    };
                    let tab_weight = match prop_keyword(tab, "weight") {
                        Some(kw) => kotlin_font_weight(kw),
                        None => weight,
                    };
                    let tab_family = if tab.prop("font").is_some() {
                        emit_font_family(tab)
                    } else {
                        family.clone()
                    };
                    let tab_fg = if node_has_prop_or_state(tab, "color") {
                        emit_stateful_color_prop(&ctx.emit, tab, "color", env, &fg)?
                    } else {
                        fg.clone()
                    };
                    let tab_acc = &tab_accent_exprs[i];
                    let val_lit = &tab_value_lits[i];
                    let click_body = match &on_change {
                        Some(c) => format!("{state_ident} = {val_lit}; {c}"),
                        None => format!("{state_ident} = {val_lit}"),
                    };
                    let tint_expr = format!(
                        "if ({dis_var}[{i}]) ({tab_fg}).copy(alpha = 0.35f) else if ({active_var} == {i}) {tab_acc} else ({tab_fg}).copy(alpha = 0.65f)"
                    );
                    let _ = writeln!(out, "{pad}            NavigationBarItem(");
                    let _ = writeln!(out, "{pad}                selected = {active_var} == {i},");
                    let _ = writeln!(out, "{pad}                onClick = {{ {click_body} }},");
                    let _ = writeln!(out, "{pad}                enabled = !({dis_var}[{i}]),");
                    if let Some(icon_name) = prop_icon(tab) {
                        let icon_call = compose_vector_icon_call(icon_name, "20.dp", &tint_expr);
                        let _ = writeln!(
                            out,
                            "{pad}                icon = {{ {icon_call} }},",
                        );
                    } else {
                        let _ = writeln!(out, "{pad}                icon = {{}},");
                    }
                    if let Some(label) = label_expr {
                        let transformed = emit_compose_text_transform_expr(&ctx.emit, tab, env, label)?;
                        let _ = writeln!(
                            out,
                            "{pad}                label = {{ BasicText(text = {transformed}, style = TextStyle(fontSize = {tab_size}, fontWeight = {tab_weight}, fontFamily = {tab_family}, color = {tint_expr})) }},"
                        );
                    }
                    if any_tab_has_accent {
                        let _ = writeln!(
                            out,
                            "{pad}                colors = NavigationBarItemDefaults.colors(selectedIconColor = {tab_acc}, selectedTextColor = {tab_acc}, indicatorColor = ({tab_acc}).copy(alpha = 0.14f), unselectedIconColor = ({tab_fg}).copy(alpha = 0.65f), unselectedTextColor = ({tab_fg}).copy(alpha = 0.65f), disabledIconColor = ({tab_fg}).copy(alpha = 0.35f), disabledTextColor = ({tab_fg}).copy(alpha = 0.35f)),"
                        );
                    }
                    let _ = writeln!(
                        out,
                        "{pad}                modifier = Modifier.testTag({tab_tag}),"
                    );
                    let _ = writeln!(out, "{pad}            )");
                }
                let _ = writeln!(out, "{pad}        }}");
                let _ = writeln!(out, "{pad}    }}");
            }
            let _ = writeln!(out, "{pad}}}");
        }
        ViewKind::RadioGroup => {
            let bind_prop = node.prop("bind").ok_or_else(|| {
                CompileError::Internal("radio-group node missing :bind".to_string())
            })?;
            let state_ident = match &bind_prop.value {
                PropValue::StateBind { name } => kotlin_ident(name),
                _ => {
                    return Err(CompileError::Internal(
                        "radio-group :bind must be a state binding".to_string(),
                    ));
                }
            };
            let option_nodes: Vec<&ViewNode> = node
                .children
                .iter()
                .filter(|c| c.kind == ViewKind::Option)
                .collect();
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
            let is_horizontal = prop_keyword(node, "direction") == Some("horizontal");
            let gap = match node.prop("gap") {
                Some(p) => emit_dp_prop(&ctx.emit, &p.value, env)?,
                None => "8.dp".to_string(),
            };
            let disabled_expr =
                emit_stateful_bool_prop(&ctx.emit, node, "disabled", env, false)?;
            let size = match node.prop("size") {
                Some(p) => emit_sp_prop(&ctx.emit, &p.value, env)?,
                None => "16.sp".to_string(),
            };
            let weight = kotlin_font_weight(prop_keyword(node, "weight").unwrap_or("regular"));
            let family = emit_font_family(node);
            let fg = emit_stateful_color_prop(
                &ctx.emit,
                node,
                "color",
                env,
                "RefinelTokens.defaultForeground",
            )?;
            let has_parent_accent = node_has_prop_or_state(node, "accent");
            let accent = if has_parent_accent {
                Some(emit_stateful_color_prop(
                    &ctx.emit,
                    node,
                    "accent",
                    env,
                    "RefinelTokens.defaultAccent",
                )?)
            } else {
                None
            };
            let on_change = build_compose_on_change_body(ctx, node, env, node_id)?;
            let modifier = build_leaf_modifier(
                ctx,
                node,
                env,
                is_root,
                test_tag,
                node_id,
                None,
                false,
                parent_stack,
                None,
            )?;
            if is_horizontal {
                let _ = writeln!(out, "{pad}Row(");
                let _ = writeln!(out, "{pad}    modifier = {modifier}.selectableGroup(),");
                let _ = writeln!(
                    out,
                    "{pad}    horizontalArrangement = Arrangement.spacedBy({gap}),"
                );
                let _ = writeln!(
                    out,
                    "{pad}    verticalAlignment = Alignment.CenterVertically,"
                );
                let _ = writeln!(out, "{pad}) {{");
            } else {
                let _ = writeln!(out, "{pad}Column(");
                let _ = writeln!(out, "{pad}    modifier = {modifier}.selectableGroup(),");
                let _ = writeln!(
                    out,
                    "{pad}    verticalArrangement = Arrangement.spacedBy({gap}),"
                );
                let _ = writeln!(out, "{pad}) {{");
            }
            if !option_nodes.is_empty() {
                for opt in &option_nodes {
                    let opt_val = match opt.prop("value").map(|p| &p.value) {
                        Some(PropValue::Literal(LiteralValue::Str(s))) => kotlin_string_literal(s),
                        _ => "\"\"".to_string(),
                    };
                    let opt_id = opt.id.as_deref().unwrap_or("");
                    let opt_tag = emit_test_tag_expr(opt_id, key_suffix);
                    let opt_dis = if node_has_prop_or_state(opt, "disabled") {
                        let d = emit_stateful_bool_prop(&ctx.emit, opt, "disabled", env, false)?;
                        format!("({disabled_expr}) || ({d})")
                    } else {
                        disabled_expr.clone()
                    };
                    let opt_size = match opt.prop("size") {
                        Some(p) => emit_sp_prop(&ctx.emit, &p.value, env)?,
                        None => size.clone(),
                    };
                    let opt_weight = match prop_keyword(opt, "weight") {
                        Some(kw) => kotlin_font_weight(kw),
                        None => weight,
                    };
                    let opt_family = if opt.prop("font").is_some() {
                        emit_font_family(opt)
                    } else {
                        family.clone()
                    };
                    let opt_fg = if node_has_prop_or_state(opt, "color") {
                        emit_stateful_color_prop(&ctx.emit, opt, "color", env, &fg)?
                    } else {
                        fg.clone()
                    };
                    let opt_accent = if node_has_prop_or_state(opt, "accent") {
                        Some(emit_stateful_color_prop(
                            &ctx.emit,
                            opt,
                            "accent",
                            env,
                            accent.as_deref().unwrap_or("RefinelTokens.defaultAccent"),
                        )?)
                    } else {
                        accent.clone()
                    };
                    let click_stmt = match &on_change {
                        Some(c) => format!("{state_ident} = {opt_val}; {c}"),
                        None => format!("{state_ident} = {opt_val}"),
                    };
                    let opt_sel = format!("{state_ident} == {opt_val}");
                    let _ = writeln!(out, "{pad}    Row(");
                    let _ = writeln!(
                        out,
                        "{pad}        modifier = Modifier.selectable(selected = {opt_sel}, enabled = !({opt_dis}), role = Role.RadioButton, onClick = {{ {click_stmt} }}).testTag({opt_tag}),"
                    );
                    let _ = writeln!(
                        out,
                        "{pad}        horizontalArrangement = Arrangement.spacedBy(8.dp),"
                    );
                    let _ = writeln!(
                        out,
                        "{pad}        verticalAlignment = Alignment.CenterVertically,"
                    );
                    let _ = writeln!(out, "{pad}    ) {{");
                    if let Some(acc) = &opt_accent {
                        let _ = writeln!(
                            out,
                            "{pad}        RadioButton(selected = {opt_sel}, onClick = null, enabled = !({opt_dis}), colors = RadioButtonDefaults.colors(selectedColor = {acc}))"
                        );
                    } else {
                        let _ = writeln!(
                            out,
                            "{pad}        RadioButton(selected = {opt_sel}, onClick = null, enabled = !({opt_dis}))"
                        );
                    }
                    if !opt.children.is_empty() {
                        for child in &opt.children {
                            emit_view_node(
                                out,
                                ctx,
                                child,
                                env,
                                key_suffix,
                                indent + 2,
                                false,
                                Some(ViewKind::HStack),
                                child_scroll_v,
                                child_scroll_h,
                            )?;
                        }
                    } else {
                        if let Some(icon_name) = prop_icon(opt) {
                            let icon_call = compose_vector_icon_call(icon_name, "16.dp", &opt_fg);
                            let _ = writeln!(out, "{pad}        {icon_call}");
                        }
                        if let Some(lbl_p) = opt.prop("label") {
                            let raw_lbl = emit_string_prop(&ctx.emit, &lbl_p.value, env)?;
                            let opt_label = emit_compose_text_transform_expr_with_parent(&ctx.emit, opt, Some(node), env, raw_lbl)?;
                            let _ = writeln!(
                                out,
                                "{pad}        BasicText(text = {opt_label}, style = TextStyle(fontSize = {opt_size}, fontWeight = {opt_weight}, fontFamily = {opt_family}, color = {opt_fg}))"
                            );
                        }
                    }
                    let _ = writeln!(out, "{pad}    }}");
                }
            } else {
                let click_stmt = match on_change {
                    Some(c) => format!("{state_ident} = __rgOpt; {c}"),
                    None => format!("{state_ident} = __rgOpt"),
                };
                let _ = writeln!(
                    out,
                    "{pad}    ({options_expr}).forEachIndexed {{ _, __rgOpt ->"
                );
                let _ = writeln!(out, "{pad}        val __rgSelected = {state_ident} == __rgOpt");
                let _ = writeln!(out, "{pad}        Row(");
                let _ = writeln!(
                    out,
                    "{pad}            modifier = Modifier.selectable(selected = __rgSelected, enabled = !({disabled_expr}), role = Role.RadioButton, onClick = {{ {click_stmt} }}),"
                );
                let _ = writeln!(
                    out,
                    "{pad}            horizontalArrangement = Arrangement.spacedBy(8.dp),"
                );
                let _ = writeln!(
                    out,
                    "{pad}            verticalAlignment = Alignment.CenterVertically,"
                );
                let _ = writeln!(out, "{pad}        ) {{");
                if let Some(acc) = &accent {
                    let _ = writeln!(
                        out,
                        "{pad}            RadioButton(selected = __rgSelected, onClick = null, enabled = !({disabled_expr}), colors = RadioButtonDefaults.colors(selectedColor = {acc}))"
                    );
                } else {
                    let _ = writeln!(
                        out,
                        "{pad}            RadioButton(selected = __rgSelected, onClick = null, enabled = !({disabled_expr}))"
                    );
                }
                let _ = writeln!(
                    out,
                    "{pad}            BasicText(text = __rgOpt, style = TextStyle(fontSize = {size}, fontWeight = {weight}, fontFamily = {family}, color = {fg}))"
                );
                let _ = writeln!(out, "{pad}        }}");
                let _ = writeln!(out, "{pad}    }}");
            }
            let _ = writeln!(out, "{pad}}}");
        }
        ViewKind::Disclosure => {
            let bind_prop = node.prop("bind").ok_or_else(|| {
                CompileError::Internal("disclosure node missing :bind".to_string())
            })?;
            let state_ident = match &bind_prop.value {
                PropValue::StateBind { name } => kotlin_ident(name),
                _ => {
                    return Err(CompileError::Internal(
                        "disclosure :bind must be a state binding".to_string(),
                    ));
                }
            };
            let label_expr = match node.prop("label") {
                Some(p) => emit_string_prop(&ctx.emit, &p.value, env)?,
                None => "\"\"".to_string(),
            };
            let disabled_expr =
                emit_stateful_bool_prop(&ctx.emit, node, "disabled", env, false)?;
            let gap = match node.prop("gap") {
                Some(p) => emit_dp_prop(&ctx.emit, &p.value, env)?,
                None => "8.dp".to_string(),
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
            let chevron_tint = if node_has_prop_or_state(node, "accent") {
                emit_stateful_color_prop(&ctx.emit, node, "accent", env, &fg)?
            } else {
                fg.clone()
            };
            let on_change = build_compose_on_change_body(ctx, node, env, node_id)?;
            let toggle_stmt = match on_change {
                Some(c) => format!("{state_ident} = !{state_ident}; {c}"),
                None => format!("{state_ident} = !{state_ident}"),
            };
            let modifier = build_container_modifier(
                ctx,
                node,
                env,
                is_root,
                test_tag,
                node_id,
                parent_stack,
                true,
            )?;
            let header_node = node
                .children
                .iter()
                .find(|c| c.kind == ViewKind::DisclosureHeader);
            let hdr_chevron_tint = if let Some(hdr) = header_node
                && node_has_prop_or_state(hdr, "accent")
            {
                emit_stateful_color_prop(&ctx.emit, hdr, "accent", env, &chevron_tint)?
            } else {
                chevron_tint.clone()
            };
            let _ = writeln!(out, "{pad}Column(modifier = {modifier}) {{");
            let _ = writeln!(out, "{pad}    Row(");
            let _ = writeln!(
                out,
                "{pad}        modifier = Modifier.fillMaxWidth().heightIn(min = 36.dp).clickable(enabled = !({disabled_expr})) {{ {toggle_stmt} }},"
            );
            let _ = writeln!(
                out,
                "{pad}        horizontalArrangement = Arrangement.spacedBy(8.dp),"
            );
            let _ = writeln!(
                out,
                "{pad}        verticalAlignment = Alignment.CenterVertically,"
            );
            let _ = writeln!(out, "{pad}    ) {{");
            if let Some(hdr) = header_node {
                let hdr_id = hdr.id.as_deref().unwrap_or("");
                let hdr_tag = emit_test_tag_expr(hdr_id, key_suffix);
                let hdr_gap = match hdr.prop("gap") {
                    Some(p) => emit_dp_prop(&ctx.emit, &p.value, env)?,
                    None => "8.dp".to_string(),
                };
                let hdr_valign = match prop_keyword(hdr, "align") {
                    Some("top") => "Alignment.Top",
                    Some("bottom") => "Alignment.Bottom",
                    _ => "Alignment.CenterVertically",
                };
                let mut hdr_mod = String::from("Modifier.weight(1f)");
                let hdr_shape = emit_corner_shape_compose(&ctx.emit, hdr, env, "0.dp")?;
                if node_has_any_radius(hdr) {
                    let _ = write!(hdr_mod, ".clip({hdr_shape})");
                }
                append_background_modifiers(&mut hdr_mod, &ctx.emit, hdr, env)?;
                append_compose_padding(&mut hdr_mod, &ctx.emit, hdr, env, None)?;
                let _ = write!(hdr_mod, ".testTag({hdr_tag})");
                let hdr_ld = prop_layout_direction(hdr);
                if let Some(ld) = hdr_ld {
                    let _ = writeln!(
                        out,
                        "{pad}        CompositionLocalProvider(LocalLayoutDirection provides {ld}) {{"
                    );
                }
                let _ = writeln!(out, "{pad}        Row(");
                let _ = writeln!(out, "{pad}            modifier = {hdr_mod},");
                let _ = writeln!(
                    out,
                    "{pad}            horizontalArrangement = Arrangement.spacedBy({hdr_gap}),"
                );
                let _ = writeln!(out, "{pad}            verticalAlignment = {hdr_valign},");
                let _ = writeln!(out, "{pad}        ) {{");
                for child in &hdr.children {
                    emit_view_node(
                        out,
                        ctx,
                        child,
                        env,
                        key_suffix,
                        indent + 3,
                        false,
                        Some(ViewKind::HStack),
                        child_scroll_v,
                        child_scroll_h,
                    )?;
                }
                let _ = writeln!(out, "{pad}        }}");
                if hdr_ld.is_some() {
                    let _ = writeln!(out, "{pad}        }}");
                }
            } else {
                if let Some(icon_name) = prop_icon(node) {
                    let icon_call = compose_vector_icon_call(icon_name, "16.dp", &chevron_tint);
                    let _ = writeln!(out, "{pad}        {icon_call}");
                }
                let transformed_label = emit_compose_text_transform_expr(&ctx.emit, node, env, label_expr)?;
                let _ = writeln!(
                    out,
                    "{pad}        BasicText(text = {transformed_label}, style = TextStyle(fontSize = {size}, fontWeight = {weight}, fontFamily = {family}, color = {fg}), modifier = Modifier.weight(1f))"
                );
            }
            let _ = writeln!(
                out,
                "{pad}        RefinelChevronIcon(expanded = {state_ident}, tint = {hdr_chevron_tint})"
            );
            let _ = writeln!(out, "{pad}    }}");
            let _ = writeln!(out, "{pad}    AnimatedVisibility(");
            let _ = writeln!(out, "{pad}        visible = {state_ident},");
            let _ = writeln!(
                out,
                "{pad}        enter = expandVertically(tween(220, easing = CubicBezierEasing(0.4f, 0f, 0.2f, 1f))) + fadeIn(tween(220, easing = CubicBezierEasing(0.4f, 0f, 0.2f, 1f))),"
            );
            let _ = writeln!(
                out,
                "{pad}        exit = shrinkVertically(tween(220, easing = CubicBezierEasing(0.4f, 0f, 0.2f, 1f))) + fadeOut(tween(220, easing = CubicBezierEasing(0.4f, 0f, 0.2f, 1f))),"
            );
            let _ = writeln!(out, "{pad}    ) {{");
            let _ = writeln!(
                out,
                "{pad}        Column(modifier = Modifier.fillMaxWidth().padding(top = {gap}), verticalArrangement = Arrangement.spacedBy({gap})) {{"
            );
            for child in &node.children {
                if matches!(
                    child.kind,
                    ViewKind::Alert
                        | ViewKind::Sheet
                        | ViewKind::Dialog
                        | ViewKind::DisclosureHeader
                ) {
                    continue;
                }
                emit_view_node(
                    out,
                    ctx,
                    child,
                    env,
                    key_suffix,
                    indent + 3,
                    false,
                    Some(ViewKind::VStack),
                    child_scroll_v,
                    child_scroll_h,
                )?;
            }
            let _ = writeln!(out, "{pad}        }}");
            let _ = writeln!(out, "{pad}    }}");
            let _ = writeln!(out, "{pad}}}");
        }
        ViewKind::Link => {
            let url_prop = node
                .prop("url")
                .ok_or_else(|| CompileError::Internal("link node missing :url".to_string()))?;
            let url_expr = emit_string_prop(&ctx.emit, &url_prop.value, env)?;
            let label_prop = node.prop("label");
            let label_expr = match label_prop {
                Some(p) => {
                    let raw = emit_string_prop(&ctx.emit, &p.value, env)?;
                    Some(emit_compose_text_transform_expr(&ctx.emit, node, env, raw)?)
                }
                None => None,
            };
            let disabled_expr = if node_has_prop_or_state(node, "disabled") {
                Some(emit_stateful_bool_prop(&ctx.emit, node, "disabled", env, false)?)
            } else {
                None
            };
            let size = emit_stateful_sp_prop(&ctx.emit, node, "size", env, "16.sp")?;
            let weight = kotlin_font_weight(prop_keyword(node, "weight").unwrap_or("medium"));
            let family = emit_font_family(node);
            let fg_raw = emit_stateful_color_prop(
                &ctx.emit,
                node,
                "color",
                env,
                "RefinelTokens.defaultForeground",
            )?;
            let fg = wrap_animated_prop("animateColorAsState", fg_raw, node, &ctx.emit, env, "color");
            let extra_style_fields = emit_compose_extra_text_style(&ctx.emit, node, env, &size)?;
            let open_body = format!(
                "val __url = ({url_expr}).trim(); if (refinelIsAllowedExternalUrl(__url)) {{ runCatching {{ __uriHandler.openUri(__url) }} }}"
            );
            let click_override = match &disabled_expr {
                Some(dis) => format!(".clickable(enabled = !({dis})) {{ {open_body} }}"),
                None => format!(".clickable {{ {open_body} }}"),
            };
            let modifier = build_leaf_modifier(
                ctx,
                node,
                env,
                is_root,
                test_tag,
                node_id,
                None,
                false,
                parent_stack,
                Some(&click_override),
            )?;
            if !node.children.is_empty() {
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
                        child_scroll_v,
                        child_scroll_h,
                    )?;
                }
                let _ = writeln!(out, "{pad}}}");
            } else if let Some(icon_name) = prop_icon(node) {
                let icon_dp = match node.prop("size") {
                    Some(p) => emit_dp_prop(&ctx.emit, &p.value, env)?,
                    None => "16.dp".to_string(),
                };
                let icon_call = compose_icon_expr(icon_name, &icon_dp, &fg);
                if let Some(label) = label_expr {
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
                    let _ = writeln!(out, "{pad}        text = {label},");
                    let _ = writeln!(out, "{pad}        style = TextStyle(");
                    let _ = writeln!(out, "{pad}            fontSize = {size},");
                    let _ = writeln!(out, "{pad}            fontWeight = {weight},");
                    let _ = writeln!(out, "{pad}            fontFamily = {family},");
                    let _ = writeln!(out, "{pad}            color = {fg},");
                    for field in &extra_style_fields {
                        let _ = writeln!(out, "{pad}            {field},");
                    }
                    let _ = writeln!(out, "{pad}        ),");
                    let _ = writeln!(out, "{pad}    )");
                    let _ = writeln!(out, "{pad}}}");
                } else {
                    let _ = writeln!(out, "{pad}Box(");
                    let _ = writeln!(out, "{pad}    modifier = {modifier},");
                    let _ = writeln!(out, "{pad}    contentAlignment = Alignment.Center,");
                    let _ = writeln!(out, "{pad}) {{");
                    let _ = writeln!(out, "{pad}    {icon_call}");
                    let _ = writeln!(out, "{pad}}}");
                }
            } else {
                let label = label_expr.unwrap_or_else(|| "\"\"".to_string());
                let _ = writeln!(out, "{pad}BasicText(");
                let _ = writeln!(out, "{pad}    text = {label},");
                let _ = writeln!(out, "{pad}    style = TextStyle(");
                let _ = writeln!(out, "{pad}        fontSize = {size},");
                let _ = writeln!(out, "{pad}        fontWeight = {weight},");
                let _ = writeln!(out, "{pad}        fontFamily = {family},");
                let _ = writeln!(out, "{pad}        color = {fg},");
                for field in &extra_style_fields {
                    let _ = writeln!(out, "{pad}        {field},");
                }
                let _ = writeln!(out, "{pad}    ),");
                let _ = writeln!(out, "{pad}    modifier = {modifier},");
                let _ = writeln!(out, "{pad})");
            }
        }
        ViewKind::If => {
            let cond = node.condition.as_ref().ok_or_else(|| {
                CompileError::Internal("if view node missing condition".to_string())
            })?;
            let cond_code = emit_expr(cond, env, Some(&ValueType::Bool), true, &ctx.emit)?;
            if let Some(tr) = if_transition_kind(node) {
                let dur = if_transition_duration_ms(node);
                let easing = "CubicBezierEasing(0.4f, 0f, 0.2f, 1f)";
                let _ = writeln!(out, "{pad}key({test_tag}) {{");
                if matches!(tr, "slide-left" | "slide-right") {
                    let _ = writeln!(
                        out,
                        "{pad}    val __isRtl = LocalLayoutDirection.current == LayoutDirection.Rtl"
                    );
                }
                let (enter_expr, exit_expr) = match tr {
                    "fade" => (
                        format!("fadeIn(tween({dur}, easing = {easing}))"),
                        format!("fadeOut(tween({dur}, easing = {easing}))"),
                    ),
                    "scale" => (
                        format!(
                            "scaleIn(tween({dur}, easing = {easing}), initialScale = 0.85f) + fadeIn(tween({dur}, easing = {easing}))"
                        ),
                        format!(
                            "scaleOut(tween({dur}, easing = {easing}), targetScale = 0.85f) + fadeOut(tween({dur}, easing = {easing}))"
                        ),
                    ),
                    "slide-up" => (
                        format!(
                            "slideInVertically(tween({dur}, easing = {easing}), initialOffsetY = {{ it }}) + fadeIn(tween({dur}, easing = {easing}))"
                        ),
                        format!(
                            "slideOutVertically(tween({dur}, easing = {easing}), targetOffsetY = {{ it }}) + fadeOut(tween({dur}, easing = {easing}))"
                        ),
                    ),
                    "slide-down" => (
                        format!(
                            "slideInVertically(tween({dur}, easing = {easing}), initialOffsetY = {{ -it }}) + fadeIn(tween({dur}, easing = {easing}))"
                        ),
                        format!(
                            "slideOutVertically(tween({dur}, easing = {easing}), targetOffsetY = {{ -it }}) + fadeOut(tween({dur}, easing = {easing}))"
                        ),
                    ),
                    "slide-left" => (
                        format!(
                            "slideInHorizontally(tween({dur}, easing = {easing}), initialOffsetX = {{ if (__isRtl) -it else it }}) + fadeIn(tween({dur}, easing = {easing}))"
                        ),
                        format!(
                            "slideOutHorizontally(tween({dur}, easing = {easing}), targetOffsetX = {{ if (__isRtl) -it else it }}) + fadeOut(tween({dur}, easing = {easing}))"
                        ),
                    ),
                    "slide-right" => (
                        format!(
                            "slideInHorizontally(tween({dur}, easing = {easing}), initialOffsetX = {{ if (__isRtl) it else -it }}) + fadeIn(tween({dur}, easing = {easing}))"
                        ),
                        format!(
                            "slideOutHorizontally(tween({dur}, easing = {easing}), targetOffsetX = {{ if (__isRtl) it else -it }}) + fadeOut(tween({dur}, easing = {easing}))"
                        ),
                    ),
                    _ => (
                        format!("fadeIn(tween({dur}, easing = {easing}))"),
                        format!("fadeOut(tween({dur}, easing = {easing}))"),
                    ),
                };
                if let Some(else_node) = node.children.get(1) {
                    let _ = writeln!(out, "{pad}    AnimatedContent(");
                    let _ = writeln!(out, "{pad}        targetState = {cond_code},");
                    let _ = writeln!(
                        out,
                        "{pad}        transitionSpec = {{ ({enter_expr}) togetherWith ({exit_expr}) }},"
                    );
                    let _ = writeln!(out, "{pad}        label = {test_tag},");
                    let _ = writeln!(out, "{pad}    ) {{ __branch ->");
                    let _ = writeln!(out, "{pad}        if (__branch) {{");
                    emit_view_node(
                        out,
                        ctx,
                        &node.children[0],
                        env,
                        key_suffix,
                        indent + 3,
                        is_root,
                        None,
                        child_scroll_v,
                        child_scroll_h,
                    )?;
                    let _ = writeln!(out, "{pad}        }} else {{");
                    emit_view_node(
                        out,
                        ctx,
                        else_node,
                        env,
                        key_suffix,
                        indent + 3,
                        is_root,
                        None,
                        child_scroll_v,
                        child_scroll_h,
                    )?;
                    let _ = writeln!(out, "{pad}        }}");
                    let _ = writeln!(out, "{pad}    }}");
                    let _ = writeln!(out, "{pad}}}");
                } else {
                    let av_fn = if matches!(parent_stack, Some(ViewKind::VStack | ViewKind::HStack)) {
                        "AnimatedVisibility"
                    } else {
                        "androidx.compose.animation.AnimatedVisibility"
                    };
                    let _ = writeln!(out, "{pad}    {av_fn}(");
                    let _ = writeln!(out, "{pad}        visible = {cond_code},");
                    let _ = writeln!(out, "{pad}        enter = {enter_expr},");
                    let _ = writeln!(out, "{pad}        exit = {exit_expr},");
                    let _ = writeln!(out, "{pad}    ) {{");
                    emit_view_node(
                        out,
                        ctx,
                        &node.children[0],
                        env,
                        key_suffix,
                        indent + 2,
                        false,
                        None,
                        child_scroll_v,
                        child_scroll_h,
                    )?;
                    let _ = writeln!(out, "{pad}    }}");
                    let _ = writeln!(out, "{pad}}}");
                }
            } else {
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
                    child_scroll_v,
                    child_scroll_h,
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
                        child_scroll_v,
                        child_scroll_h,
                    )?;
                }
                let _ = writeln!(out, "{pad}    }}");
                let _ = writeln!(out, "{pad}}}");
            }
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

            let shadow_len = ctx.emit.shadow_len();
            let mut loop_env = env.clone();
            loop_env.insert(for_loop.item_name.as_str(), elem_ty);
            ctx.emit.push_shadow(&for_loop.item_name);

            let next_suffix = match key_suffix {
                Some(existing) => format!("{existing}#${{{key_var}}}"),
                None => format!("#${{{key_var}}}"),
            };

            let res = if let Some(key_expr) = &for_loop.key {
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
                    child_scroll_v,
                    child_scroll_h,
                )?;
                let _ = writeln!(out, "{pad}    }}");
                let _ = writeln!(out, "{pad}}}");
                Ok(())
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
                    child_scroll_v,
                    child_scroll_h,
                )?;
                let _ = writeln!(out, "{pad}    }}");
                let _ = writeln!(out, "{pad}}}");
                Ok(())
            };
            ctx.emit.pop_shadow_to(shadow_len);
            res?;
        }
        ViewKind::Icon => {
            let base_icon = prop_icon(node).ok_or_else(|| {
                CompileError::Internal("icon node missing :icon property".to_string())
            })?;
            let size_dp = emit_stateful_dp_prop(&ctx.emit, node, "size", env, "24.dp")?;
            let fg_raw = emit_stateful_color_prop(
                &ctx.emit,
                node,
                "color",
                env,
                "RefinelTokens.defaultForeground",
            )?;
            let fg = wrap_animated_prop("animateColorAsState", fg_raw, node, &ctx.emit, env, "color");
            let modifier = build_leaf_modifier(
                ctx,
                node,
                env,
                is_root,
                test_tag,
                node_id,
                None,
                false,
                parent_stack,
                None,
            )?;
            let has_state_icon = node.states.iter().any(|s| s.prop("icon").is_some());
            let _ = writeln!(out, "{pad}Box(");
            let _ = writeln!(out, "{pad}    modifier = {modifier},");
            let _ = writeln!(out, "{pad}    contentAlignment = Alignment.Center,");
            let _ = writeln!(out, "{pad}) {{");
            if has_state_icon {
                let mut acc = compose_vector_icon_call(base_icon, &size_dp, &fg);
                for st in &node.states {
                    if let Some(PropValue::IconRef { name, .. }) = st.prop("icon").map(|p| &p.value) {
                        let cond = emit_expr(&st.condition, env, Some(&ValueType::Bool), true, &ctx.emit)?;
                        let call = compose_vector_icon_call(name, &size_dp, &fg);
                        acc = format!("if ({cond}) {{ {call} }} else {{ {acc} }}");
                    }
                }
                let _ = writeln!(out, "{pad}    {acc}");
            } else {
                let icon_call = compose_vector_icon_call(base_icon, &size_dp, &fg);
                let _ = writeln!(out, "{pad}    {icon_call}");
            }
            let _ = writeln!(out, "{pad}}}");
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
            if (kf.scale - 1.0).abs() > f32::EPSILON || kf.rotate.abs() > f32::EPSILON {
                format!(
                    "RefinelKeyframe({}f, {}f, {}f, {}f, {}f, {}f)",
                    format_decimal(kf.at_percent, 3),
                    format_decimal(kf.opacity, 4),
                    format_decimal(kf.x, 3),
                    format_decimal(kf.y, 3),
                    format_decimal(kf.scale, 4),
                    format_decimal(kf.rotate, 3),
                )
            } else {
                format!(
                    "RefinelKeyframe({}f, {}f, {}f, {}f)",
                    format_decimal(kf.at_percent, 3),
                    format_decimal(kf.opacity, 4),
                    format_decimal(kf.x, 3),
                    format_decimal(kf.y, 3),
                )
            }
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
    let pt = node.prop("padding-top");
    let pr = node.prop("padding-right");
    let pb = node.prop("padding-bottom");
    let pl = node.prop("padding-left");
    let px = node.prop("padding-x");
    let py = node.prop("padding-y");
    let base = node.prop("padding");
    if pt.is_some() || pr.is_some() || pb.is_some() || pl.is_some() {
        let top = match pt.or(py).or(base) {
            Some(p) => emit_dp_prop(ctx, &p.value, env)?,
            None => "0.dp".to_string(),
        };
        let end = match pr.or(px).or(base) {
            Some(p) => emit_dp_prop(ctx, &p.value, env)?,
            None => "0.dp".to_string(),
        };
        let bottom = match pb.or(py).or(base) {
            Some(p) => emit_dp_prop(ctx, &p.value, env)?,
            None => "0.dp".to_string(),
        };
        let start = match pl.or(px).or(base) {
            Some(p) => emit_dp_prop(ctx, &p.value, env)?,
            None => "0.dp".to_string(),
        };
        let _ = write!(
            modifier,
            ".padding(start = {start}, top = {top}, end = {end}, bottom = {bottom})"
        );
    } else if px.is_some() || py.is_some() {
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
    let mt = node.prop("margin-top");
    let mr = node.prop("margin-right");
    let mb = node.prop("margin-bottom");
    let ml = node.prop("margin-left");
    let mx = node.prop("margin-x");
    let my = node.prop("margin-y");
    let base = node.prop("margin");
    if mt.is_some() || mr.is_some() || mb.is_some() || ml.is_some() {
        let top = match mt.or(my).or(base) {
            Some(p) => emit_dp_prop(ctx, &p.value, env)?,
            None => "0.dp".to_string(),
        };
        let end = match mr.or(mx).or(base) {
            Some(p) => emit_dp_prop(ctx, &p.value, env)?,
            None => "0.dp".to_string(),
        };
        let bottom = match mb.or(my).or(base) {
            Some(p) => emit_dp_prop(ctx, &p.value, env)?,
            None => "0.dp".to_string(),
        };
        let start = match ml.or(mx).or(base) {
            Some(p) => emit_dp_prop(ctx, &p.value, env)?,
            None => "0.dp".to_string(),
        };
        let _ = write!(
            modifier,
            ".padding(start = {start}, top = {top}, end = {end}, bottom = {bottom})"
        );
    } else if mx.is_some() || my.is_some() {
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

fn append_z_index_modifier(
    modifier: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
) -> Result<(), CompileError> {
    if node_has_prop_or_state(node, "z-index") {
        let base = match node.prop("z-index") {
            Some(p) => emit_float_kt(ctx, &p.value, env)?,
            None => "0f".to_string(),
        };
        let z = emit_stateful_expr_kt(ctx, node, "z-index", env, base, |v| {
            emit_float_kt(ctx, v, env)
        })?;
        let _ = write!(modifier, ".zIndex({z})");
    }
    Ok(())
}

fn append_a11y_modifiers(
    modifier: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
) -> Result<(), CompileError> {
    let mut sem_stmts = Vec::new();
    if node_has_prop_or_state(node, "a11y-label") {
        let lbl = emit_stateful_string_prop(ctx, node, "a11y-label", env, "\"\"")?;
        sem_stmts.push(format!("this.contentDescription = {lbl}"));
    }
    if let Some(role_kw) = prop_keyword(node, "a11y-role") {
        match role_kw {
            "header" => sem_stmts.push("this.heading()".to_string()),
            "button" => sem_stmts.push("this.role = Role.Button".to_string()),
            "image" => sem_stmts.push("this.role = Role.Image".to_string()),
            _ => {}
        }
    }
    if !sem_stmts.is_empty() {
        let _ = write!(modifier, ".semantics {{ {} }}", sem_stmts.join("; "));
    }
    if node_has_prop_or_state(node, "a11y-hidden") {
        if node.states.is_empty()
            && matches!(
                node.prop("a11y-hidden").map(|p| &p.value),
                Some(PropValue::Literal(LiteralValue::Bool(true)))
            )
        {
            modifier.push_str(".clearAndSetSemantics {}");
        } else if node.states.is_empty()
            && matches!(
                node.prop("a11y-hidden").map(|p| &p.value),
                Some(PropValue::Literal(LiteralValue::Bool(false)))
            )
        {
            // Explicit false literal: no-op
        } else {
            let hidden_expr = emit_stateful_bool_prop(ctx, node, "a11y-hidden", env, false)?;
            let _ = write!(
                modifier,
                ".then(if ({hidden_expr}) Modifier.clearAndSetSemantics {{}} else Modifier)"
            );
        }
    }
    Ok(())
}

fn append_compose_gesture_modifier(
    modifier: &mut String,
    ctx: &ScreenCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    node_id: &str,
) -> Result<(), CompileError> {
    let tap_body = build_compose_tap_body(ctx, node, env, node_id)?;
    let long_press_body = build_compose_action_prop(ctx, node, "on-long-press", env)?;
    let double_tap_body = build_compose_action_prop(ctx, node, "on-double-tap", env)?;
    if long_press_body.is_some() || double_tap_body.is_some() {
        let mut args = Vec::new();
        if tap_body.is_empty() {
            args.push("onClick = {}".to_string());
        } else {
            args.push(format!("onClick = {{ {tap_body} }}"));
        }
        if let Some(dt) = double_tap_body {
            args.push(format!("onDoubleClick = {{ {dt} }}"));
        }
        if let Some(lp) = long_press_body {
            args.push(format!("onLongClick = {{ {lp} }}"));
        }
        let _ = write!(modifier, ".combinedClickable({})", args.join(", "));
    } else if !tap_body.is_empty() {
        let _ = write!(modifier, ".clickable {{ {tap_body} }}");
    }
    Ok(())
}

fn emit_flex_weight_modifier(
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    parent_stack: Option<ViewKind>,
) -> Result<Option<String>, CompileError> {
    if !matches!(parent_stack, Some(ViewKind::HStack | ViewKind::VStack)) {
        return Ok(None);
    }
    let Some(flex_prop) = node.prop("flex") else {
        return Ok(None);
    };
    let w_expr = match &flex_prop.value {
        PropValue::Literal(LiteralValue::Int(i)) => {
            format!("{}f", format_number((*i as f64).max(0.001)))
        }
        PropValue::Literal(LiteralValue::Float(f)) => {
            format!("{}f", format_number(f.max(0.001)))
        }
        PropValue::Expr { expr, .. } => {
            let code = emit_expr(expr, env, None, true, ctx)?;
            format!("({code}).toFloat().coerceAtLeast(0.001f)")
        }
        _ => return Ok(None),
    };
    Ok(Some(format!(".weight({w_expr}, fill = true)")))
}

fn append_ignores_safe_area_modifier(
    modifier: &mut String,
    node: &ViewNode,
    is_root: bool,
) {
    if !is_root {
        return;
    }
    match SafeAreaMode::from_node(node) {
        SafeAreaMode::AllInsets => modifier.push_str(".safeDrawingPadding()"),
        SafeAreaMode::IgnoreAll => {}
        SafeAreaMode::IgnoreTop => modifier.push_str(
            ".windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom + WindowInsetsSides.Horizontal))",
        ),
        SafeAreaMode::IgnoreBottom => modifier.push_str(
            ".windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal))",
        ),
        SafeAreaMode::IgnoreHorizontal => modifier.push_str(
            ".windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Vertical))",
        ),
        SafeAreaMode::IgnoreVertical => modifier.push_str(
            ".windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal))",
        ),
    }
}

fn append_offset_modifier(
    modifier: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
) -> Result<(), CompileError> {
    let has_x = node_has_prop_or_state(node, "offset-x");
    let has_y = node_has_prop_or_state(node, "offset-y");
    if !has_x && !has_y {
        return Ok(());
    }
    let ox = if has_x {
        let base = emit_stateful_dp_prop(ctx, node, "offset-x", env, "0.dp")?;
        wrap_animated_prop("animateDpAsState", base, node, ctx, env, "offset-x")
    } else {
        "0.dp".to_string()
    };
    let oy = if has_y {
        let base = emit_stateful_dp_prop(ctx, node, "offset-y", env, "0.dp")?;
        wrap_animated_prop("animateDpAsState", base, node, ctx, env, "offset-y")
    } else {
        "0.dp".to_string()
    };
    let _ = write!(modifier, ".offset(x = {ox}, y = {oy})");
    Ok(())
}

fn node_will_statically_clip(node: &ViewNode, always_clip: bool) -> bool {
    if node_has_prop_or_state(node, "clip") {
        if node.states.iter().any(|s| s.prop("clip").is_some()) {
            return false;
        }
        return matches!(
            node.prop("clip").map(|p| &p.value),
            Some(PropValue::Literal(LiteralValue::Bool(true)))
        );
    }
    always_clip
}

fn append_clip_modifier(
    modifier: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    shape_expr: &str,
    always_clip: bool,
) -> Result<(), CompileError> {
    let has_explicit = node_has_prop_or_state(node, "clip");
    if has_explicit {
        let has_state_clip = node.states.iter().any(|s| s.prop("clip").is_some());
        if !has_state_clip {
            match node.prop("clip").map(|p| &p.value) {
                Some(PropValue::Literal(LiteralValue::Bool(true))) => {
                    let _ = write!(modifier, ".clip({shape_expr})");
                    return Ok(());
                }
                Some(PropValue::Literal(LiteralValue::Bool(false))) => {
                    return Ok(());
                }
                _ => {}
            }
        }
        let clip_expr = emit_stateful_bool_prop(ctx, node, "clip", env, always_clip)?;
        let _ = write!(
            modifier,
            ".then(if ({clip_expr}) Modifier.clip({shape_expr}) else Modifier)"
        );
        return Ok(());
    }
    if always_clip {
        let _ = write!(modifier, ".clip({shape_expr})");
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn build_container_modifier(
    ctx: &ScreenCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    is_root: bool,
    test_tag: &str,
    node_id: &str,
    parent_stack: Option<ViewKind>,
    skip_scroll: bool,
) -> Result<String, CompileError> {
    let mut modifier = String::from("Modifier");
    if let Some(w) = emit_flex_weight_modifier(&ctx.emit, node, env, parent_stack)? {
        modifier.push_str(&w);
    }
    append_compose_margin(&mut modifier, &ctx.emit, node, env)?;
    append_size_modifiers(&mut modifier, &ctx.emit, node, env, is_root, parent_stack)?;
    append_offset_modifier(&mut modifier, &ctx.emit, node, env)?;
    append_shadow_modifier(&mut modifier, &ctx.emit, node, env)?;
    let shape_expr = emit_corner_shape_compose(&ctx.emit, node, env, "0.dp")?;
    append_clip_modifier(&mut modifier, &ctx.emit, node, env, &shape_expr, false)?;
    let bg_shape = if node_has_any_radius(node) && !node_will_statically_clip(node, false) {
        Some(shape_expr.as_str())
    } else {
        None
    };
    append_background_modifiers_with_default_and_shape(&mut modifier, &ctx.emit, node, env, "Color.Transparent", bg_shape)?;
    append_border_modifier(&mut modifier, &ctx.emit, node, env, &shape_expr)?;
    append_compose_gesture_modifier(&mut modifier, ctx, node, env, node_id)?;
    if !skip_scroll {
        match ScrollAxis::from_node(node) {
            ScrollAxis::Vertical => modifier.push_str(".verticalScroll(rememberScrollState())"),
            ScrollAxis::Horizontal => {
                modifier.push_str(".horizontalScroll(rememberScrollState())")
            }
            ScrollAxis::Both => {
                modifier.push_str(
                    ".verticalScroll(rememberScrollState()).horizontalScroll(rememberScrollState())",
                );
            }
            ScrollAxis::None => {}
        }
    }
    append_ignores_safe_area_modifier(&mut modifier, node, is_root);
    append_compose_padding(&mut modifier, &ctx.emit, node, env, Some("0.dp"))?;
    append_z_index_modifier(&mut modifier, &ctx.emit, node, env)?;
    append_visual_effects_modifiers(&mut modifier, &ctx.emit, node, env)?;
    append_interaction_track_modifiers(&mut modifier, &ctx.emit, node, test_tag);
    if let Some(anim) = compose_animation_modifier(node, &ctx.emit) {
        modifier.push_str(&anim);
    }
    append_a11y_modifiers(&mut modifier, &ctx.emit, node, env)?;
    let _ = write!(modifier, ".testTag({test_tag})");
    Ok(modifier)
}

#[allow(clippy::too_many_arguments)]
fn build_leaf_modifier(
    ctx: &ScreenCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    is_root: bool,
    test_tag: &str,
    node_id: &str,
    default_padding: Option<&str>,
    always_clip: bool,
    parent_stack: Option<ViewKind>,
    click_override: Option<&str>,
) -> Result<String, CompileError> {
    let mut modifier = String::from("Modifier");
    if let Some(w) = emit_flex_weight_modifier(&ctx.emit, node, env, parent_stack)? {
        modifier.push_str(&w);
    }
    append_compose_margin(&mut modifier, &ctx.emit, node, env)?;
    append_size_modifiers(&mut modifier, &ctx.emit, node, env, is_root, parent_stack)?;
    append_offset_modifier(&mut modifier, &ctx.emit, node, env)?;
    append_shadow_modifier(&mut modifier, &ctx.emit, node, env)?;
    let shape_expr = emit_corner_shape_compose(&ctx.emit, node, env, "0.dp")?;
    append_clip_modifier(&mut modifier, &ctx.emit, node, env, &shape_expr, always_clip)?;
    let bg_shape = if node_has_any_radius(node) && !node_will_statically_clip(node, always_clip) {
        Some(shape_expr.as_str())
    } else {
        None
    };
    append_background_modifiers_with_default_and_shape(&mut modifier, &ctx.emit, node, env, "Color.Transparent", bg_shape)?;
    append_border_modifier(&mut modifier, &ctx.emit, node, env, &shape_expr)?;
    if let Some(click) = click_override {
        modifier.push_str(click);
    } else {
        append_compose_gesture_modifier(&mut modifier, ctx, node, env, node_id)?;
    }
    append_ignores_safe_area_modifier(&mut modifier, node, is_root);
    append_compose_padding(&mut modifier, &ctx.emit, node, env, default_padding)?;
    append_z_index_modifier(&mut modifier, &ctx.emit, node, env)?;
    append_visual_effects_modifiers(&mut modifier, &ctx.emit, node, env)?;
    append_interaction_track_modifiers(&mut modifier, &ctx.emit, node, test_tag);
    if let Some(anim) = compose_animation_modifier(node, &ctx.emit) {
        modifier.push_str(&anim);
    }
    append_a11y_modifiers(&mut modifier, &ctx.emit, node, env)?;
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
    append_border_modifier_with_default_radius(modifier, ctx, node, env, shape_expr, "0.dp")
}

fn append_border_modifier_with_default_radius(
    modifier: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    shape_expr: &str,
    default_radius_dp: &str,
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
    let raw_color = emit_stateful_color_prop(
        ctx,
        node,
        "border-color",
        env,
        "RefinelTokens.defaultForeground",
    )?;
    let color = wrap_animated_prop("animateColorAsState", raw_color, node, ctx, env, "border-color");
    let border_style = prop_keyword(node, "border-style").unwrap_or("solid");
    let is_dashed = border_style == "dashed";
    let is_dotted = border_style == "dotted";

    if !has_per_side {
        let width = emit_stateful_dp_prop(ctx, node, "border", env, "0.dp")?;
        if !is_dashed && !is_dotted {
            let _ = write!(modifier, ".border({width}, {color}, {shape_expr})");
            return Ok(());
        }
        let (tl, tr, br, bl) = emit_corner_radii_dp(ctx, node, env, default_radius_dp)?;
        let (cap, pe) = if is_dashed {
            (
                "StrokeCap.Butt",
                "PathEffect.dashPathEffect(floatArrayOf(maxOf(__w * 4f, 6.dp.toPx()), maxOf(__w * 3f, 4.dp.toPx())), 0f)",
            )
        } else {
            (
                "StrokeCap.Round",
                "PathEffect.dashPathEffect(floatArrayOf(0.01f, maxOf(__w * 2.5f, 4.dp.toPx())), 0f)",
            )
        };
        let _ = write!(
            modifier,
            ".let {{ __m -> val __bc = {color}; val __tl = {tl}; val __tr = {tr}; val __br = {br}; val __bl = {bl}; __m.drawWithContent {{ drawContent(); val __w = ({width}).toPx(); val __half = __w / 2f; if (__w > 0f && size.width > __w && size.height > __w) {{ val __shape = RoundedCornerShape(topStart = (__tl.toPx() - __half).coerceAtLeast(0f), topEnd = (__tr.toPx() - __half).coerceAtLeast(0f), bottomEnd = (__br.toPx() - __half).coerceAtLeast(0f), bottomStart = (__bl.toPx() - __half).coerceAtLeast(0f)); val __outline = __shape.createOutline(Size(size.width - __w, size.height - __w), layoutDirection, this); translate(__half, __half) {{ drawOutline(outline = __outline, color = __bc, style = Stroke(width = __w, cap = {cap}, pathEffect = {pe})) }} }} }} }}"
        );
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
    if !is_dashed && !is_dotted {
        if node_has_any_radius(node) {
            let (tl, tr, br, bl) = emit_corner_radii_dp(ctx, node, env, default_radius_dp)?;
            let _ = write!(
                modifier,
                ".let {{ __m -> val __bc = {color}; val __tl = {tl}; val __tr = {tr}; val __br = {br}; val __bl = {bl}; __m.drawWithContent {{ drawContent(); val __t = ({top}).toPx(); val __r = ({right}).toPx(); val __b = ({bottom}).toPx(); val __l = ({left}).toPx(); val __rMax = minOf(size.width, size.height) / 2f; val __isCircle = __rMax > 0f && __tl.toPx() >= __rMax && __tr.toPx() >= __rMax && __br.toPx() >= __rMax && __bl.toPx() >= __rMax; if (__isCircle) {{ val __sw = maxOf(__t, __r, __b, __l); if (__sw > 0f && size.width > __sw && size.height > __sw) {{ val __arcTl = Offset(__sw / 2f, __sw / 2f); val __arcSz = Size(size.width - __sw, size.height - __sw); val __stroke = Stroke(width = __sw, cap = StrokeCap.Round); if (__t > 0f) drawArc(color = __bc, startAngle = -135f, sweepAngle = 90f, useCenter = false, topLeft = __arcTl, size = __arcSz, style = __stroke); if (__r > 0f) drawArc(color = __bc, startAngle = -45f, sweepAngle = 90f, useCenter = false, topLeft = __arcTl, size = __arcSz, style = __stroke); if (__b > 0f) drawArc(color = __bc, startAngle = 45f, sweepAngle = 90f, useCenter = false, topLeft = __arcTl, size = __arcSz, style = __stroke); if (__l > 0f) drawArc(color = __bc, startAngle = 135f, sweepAngle = 90f, useCenter = false, topLeft = __arcTl, size = __arcSz, style = __stroke) }} }} else {{ if (__t > 0f) drawLine(__bc, Offset(0f, __t / 2f), Offset(size.width, __t / 2f), strokeWidth = __t); if (__b > 0f) drawLine(__bc, Offset(0f, size.height - __b / 2f), Offset(size.width, size.height - __b / 2f), strokeWidth = __b); if (__l > 0f) drawLine(__bc, Offset(__l / 2f, 0f), Offset(__l / 2f, size.height), strokeWidth = __l); if (__r > 0f) drawLine(__bc, Offset(size.width - __r / 2f, 0f), Offset(size.width - __r / 2f, size.height), strokeWidth = __r) }} }} }}"
            );
        } else {
            let _ = write!(
                modifier,
                ".let {{ __m -> val __bc = {color}; __m.drawWithContent {{ drawContent(); val __t = ({top}).toPx(); val __r = ({right}).toPx(); val __b = ({bottom}).toPx(); val __l = ({left}).toPx(); if (__t > 0f) drawLine(__bc, Offset(0f, __t / 2f), Offset(size.width, __t / 2f), strokeWidth = __t); if (__b > 0f) drawLine(__bc, Offset(0f, size.height - __b / 2f), Offset(size.width, size.height - __b / 2f), strokeWidth = __b); if (__l > 0f) drawLine(__bc, Offset(__l / 2f, 0f), Offset(__l / 2f, size.height), strokeWidth = __l); if (__r > 0f) drawLine(__bc, Offset(size.width - __r / 2f, 0f), Offset(size.width - __r / 2f, size.height), strokeWidth = __r) }} }}"
            );
        }
    } else {
        let (cap, pe_fn) = if is_dashed {
            (
                "StrokeCap.Butt",
                "{ __sw: Float -> PathEffect.dashPathEffect(floatArrayOf(maxOf(__sw * 4f, 6.dp.toPx()), maxOf(__sw * 3f, 4.dp.toPx())), 0f) }",
            )
        } else {
            (
                "StrokeCap.Round",
                "{ __sw: Float -> PathEffect.dashPathEffect(floatArrayOf(0.01f, maxOf(__sw * 2.5f, 4.dp.toPx())), 0f) }",
            )
        };
        let _ = write!(
            modifier,
            ".let {{ __m -> val __bc = {color}; __m.drawWithContent {{ drawContent(); val __mkPe = {pe_fn}; val __t = ({top}).toPx(); val __r = ({right}).toPx(); val __b = ({bottom}).toPx(); val __l = ({left}).toPx(); if (__t > 0f) drawLine(__bc, Offset(0f, __t / 2f), Offset(size.width, __t / 2f), strokeWidth = __t, cap = {cap}, pathEffect = __mkPe(__t)); if (__b > 0f) drawLine(__bc, Offset(0f, size.height - __b / 2f), Offset(size.width, size.height - __b / 2f), strokeWidth = __b, cap = {cap}, pathEffect = __mkPe(__b)); if (__l > 0f) drawLine(__bc, Offset(__l / 2f, 0f), Offset(__l / 2f, size.height), strokeWidth = __l, cap = {cap}, pathEffect = __mkPe(__l)); if (__r > 0f) drawLine(__bc, Offset(size.width - __r / 2f, 0f), Offset(size.width - __r / 2f, size.height), strokeWidth = __r, cap = {cap}, pathEffect = __mkPe(__r)) }} }}"
        );
    }
    Ok(())
}

fn append_shadow_modifier(
    modifier: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
) -> Result<(), CompileError> {
    append_shadow_modifier_with_default_radius(modifier, ctx, node, env, "0.dp")
}

fn append_shadow_modifier_with_default_radius(
    modifier: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    default_radius_dp: &str,
) -> Result<(), CompileError> {
    if node_has_structured_shadow(node) {
        let color_expr = if node_has_prop_or_state(node, "shadow-color") {
            let raw = emit_stateful_color_prop(
                ctx,
                node,
                "shadow-color",
                env,
                "Color.Black.copy(alpha = 0.2f)",
            )?;
            wrap_animated_prop("animateColorAsState", raw, node, ctx, env, "shadow-color")
        } else if let Some(prop) = node.prop("shadow") {
            match &prop.value {
                PropValue::Literal(LiteralValue::Int(i)) => {
                    let alpha = refinel_core::shadow_alpha(*i as f64);
                    format!("Color.Black.copy(alpha = {}f)", format_number(alpha))
                }
                PropValue::Literal(LiteralValue::Float(f)) => {
                    let alpha = refinel_core::shadow_alpha(*f);
                    format!("Color.Black.copy(alpha = {}f)", format_number(alpha))
                }
                PropValue::Expr { expr, .. } => {
                    let code = emit_expr(expr, env, None, true, ctx)?;
                    format!("Color.Black.copy(alpha = (({code}) / 100f).coerceIn(0f, 1f))")
                }
                _ => "Color.Black.copy(alpha = 0.2f)".to_string(),
            }
        } else {
            "Color.Black.copy(alpha = 0.2f)".to_string()
        };
        let ox = if node_has_prop_or_state(node, "shadow-x") {
            let raw = emit_stateful_dp_prop(ctx, node, "shadow-x", env, "0.dp")?;
            wrap_animated_prop("animateDpAsState", raw, node, ctx, env, "shadow-x")
        } else {
            "0.dp".to_string()
        };
        let oy = if node_has_prop_or_state(node, "shadow-y") {
            let raw = emit_stateful_dp_prop(ctx, node, "shadow-y", env, "4.dp")?;
            wrap_animated_prop("animateDpAsState", raw, node, ctx, env, "shadow-y")
        } else {
            "4.dp".to_string()
        };
        let blur = if node_has_prop_or_state(node, "shadow-blur") {
            let raw = emit_stateful_dp_prop(ctx, node, "shadow-blur", env, "12.dp")?;
            wrap_animated_prop("animateDpAsState", raw, node, ctx, env, "shadow-blur")
        } else {
            "12.dp".to_string()
        };
        let spread = if node_has_prop_or_state(node, "shadow-spread") {
            let raw = emit_stateful_dp_prop(ctx, node, "shadow-spread", env, "0.dp")?;
            wrap_animated_prop("animateDpAsState", raw, node, ctx, env, "shadow-spread")
        } else {
            "0.dp".to_string()
        };
        let (tl, tr, br, bl) = emit_corner_radii_dp(ctx, node, env, default_radius_dp)?;
        let _ = write!(
            modifier,
            ".refinelDropShadow(color = {color_expr}, offsetX = {ox}, offsetY = {oy}, blurRadius = {blur}, spread = {spread}, topLeft = {tl}, topRight = {tr}, bottomRight = {br}, bottomLeft = {bl})"
        );
        return Ok(());
    }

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
    let shape_expr = emit_corner_shape_compose(ctx, node, env, default_radius_dp)?;
    let _ = write!(
        modifier,
        ".shadow(elevation = {elevation_code}, shape = {shape_expr}, clip = false, ambientColor = Color.Black.copy(alpha = {alpha_code}), spotColor = Color.Black.copy(alpha = {alpha_code}))"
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
) -> (String, Option<String>, Option<&'a str>) {
    match pattern {
        Pattern::Wildcard(_) => ("else".to_string(), None, None),
        Pattern::Binding(name, _) => {
            if let Some(ty) = scrut_ty {
                arm_env.insert(name.as_str(), ty.clone());
            }
            (
                "else".to_string(),
                Some(format!("val {} = {mvar}", kotlin_ident(name))),
                Some(name.as_str()),
            )
        }
        Pattern::Int(i, _) => (i.to_string(), None, None),
        Pattern::Bool(b, _) => (b.to_string(), None, None),
        Pattern::Str(s, _) => (kotlin_string_literal(s), None, None),
        Pattern::None(_) => ("RefinelOption.None".to_string(), None, None),
        Pattern::Some { inner, .. } => {
            let (bind, bname) = if let Some(name) = inner.binding_name() {
                if let Some(ValueType::Option(t)) = scrut_ty {
                    arm_env.insert(name, (**t).clone());
                }
                (
                    Some(format!("val {} = {mvar}.value", kotlin_ident(name))),
                    Some(name),
                )
            } else {
                (None, None)
            };
            ("is RefinelOption.Some".to_string(), bind, bname)
        }
        Pattern::Ok { inner, .. } => {
            let (bind, bname) = if let Some(name) = inner.binding_name() {
                if let Some(ValueType::Result { ok, .. }) = scrut_ty {
                    arm_env.insert(name, (**ok).clone());
                }
                (
                    Some(format!("val {} = {mvar}.value", kotlin_ident(name))),
                    Some(name),
                )
            } else {
                (None, None)
            };
            ("is RefinelResult.Ok".to_string(), bind, bname)
        }
        Pattern::Err { inner, .. } => {
            let (bind, bname) = if let Some(name) = inner.binding_name() {
                if let Some(ValueType::Result { err, .. }) = scrut_ty {
                    arm_env.insert(name, (**err).clone());
                }
                (
                    Some(format!("val {} = {mvar}.value", kotlin_ident(name))),
                    Some(name),
                )
            } else {
                (None, None)
            };
            ("is RefinelResult.Err".to_string(), bind, bname)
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
                let (bind, bname) = if let Some(name) = pp.binding_name() {
                    arm_env.insert(name, p_ty.clone());
                    (
                        Some(format!("val {} = {mvar}.value", kotlin_ident(name))),
                        Some(name),
                    )
                } else {
                    (None, None)
                };
                (format!("is {ename}.{vname}"), bind, bname)
            } else {
                (format!("{ename}.{vname}"), None, None)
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
            } else if !ctx.in_pure_fn.get() && !ctx.is_shadowed(name) {
                if let Some(screen) = ctx.screen {
                    if screen.find_derived(name).is_some() {
                        return Ok(format!("__derived_{}()", kotlin_raw_ident(name)));
                    }
                    let shadowed_by_screen = screen.states.iter().any(|s| s.name == *name)
                        || screen.params.iter().any(|p| p.name == *name);
                    if !shadowed_by_screen && ctx.app.find_derived(name).is_some() {
                        return Ok(format!("__refinelStore.{}", kotlin_ident(name)));
                    }
                }
                Ok(kotlin_ident(name))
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
            let shadow_len = ctx.shadow_len();
            let mut local_env = env.clone();
            let mut stmts = Vec::with_capacity(bindings.len() + 1);
            for b in bindings {
                let b_ty = infer_expr_type(ctx.app, ctx.screen, &b.value, &local_env, None);
                let b_code = match emit_expr(&b.value, &local_env, b_ty.as_ref(), true, ctx) {
                    Ok(c) => c,
                    Err(e) => {
                        ctx.pop_shadow_to(shadow_len);
                        return Err(e);
                    }
                };
                stmts.push(format!("val {} = {b_code}", kotlin_ident(&b.name)));
                if let Some(ty) = b_ty {
                    local_env.insert(b.name.as_str(), ty);
                }
                ctx.push_shadow(&b.name);
            }
            let body_code = emit_expr_coerced(body, &local_env, expected, ctx);
            ctx.pop_shadow_to(shadow_len);
            stmts.push(body_code?);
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
                let shadow_len = ctx.shadow_len();
                let mut arm_env = env.clone();
                let (cond_pat, bind, bname) = emit_kotlin_pattern(
                    &arm.pattern,
                    scrut_ty.as_ref(),
                    &mvar,
                    &mut arm_env,
                    ctx.app,
                );
                if let Some(bn) = bname {
                    ctx.push_shadow(bn);
                }
                let body_code = emit_expr_coerced(&arm.body, &arm_env, ret_ty.as_ref(), ctx);
                ctx.pop_shadow_to(shadow_len);
                let body_code = body_code?;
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
            match capability.as_str() {
                "device/uuid" => return Ok("RefinelDevice.uuid()".to_string()),
                "clock/now-ms" => return Ok("RefinelClock.nowMs()".to_string()),
                _ => {}
            }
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
                "http/put-json" => {
                    if args.len() < 2 || args.len() > 3 {
                        return Err(CompileError::Internal(
                            "http/put-json expects a URL, a JSON body, and optional headers"
                                .to_string(),
                        ));
                    }
                    let body = args.get(1).ok_or_else(|| {
                        CompileError::Internal("http/put-json requires 2 arguments".to_string())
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
                            "RefinelHttp.putJson({arg_code}, {body_code}, {headers_code})"
                        ))
                    } else {
                        Ok(format!("RefinelHttp.putJson({arg_code}, {body_code})"))
                    }
                }
                "http/patch-json" => {
                    if args.len() < 2 || args.len() > 3 {
                        return Err(CompileError::Internal(
                            "http/patch-json expects a URL, a JSON body, and optional headers"
                                .to_string(),
                        ));
                    }
                    let body = args.get(1).ok_or_else(|| {
                        CompileError::Internal("http/patch-json requires 2 arguments".to_string())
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
                            "RefinelHttp.patchJson({arg_code}, {body_code}, {headers_code})"
                        ))
                    } else {
                        Ok(format!("RefinelHttp.patchJson({arg_code}, {body_code})"))
                    }
                }
                "http/delete" => {
                    if args.is_empty() || args.len() > 2 {
                        return Err(CompileError::Internal(
                            "http/delete expects a URL and optional headers".to_string(),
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
                        Ok(format!("RefinelHttp.delete({arg_code}, {headers_code})"))
                    } else {
                        Ok(format!("RefinelHttp.delete({arg_code})"))
                    }
                }
                "storage/get" => Ok(format!("RefinelStorage.get(context, {arg_code})")),
                "storage/set" => {
                    let val = args.get(1).ok_or_else(|| {
                        CompileError::Internal("storage/set requires 2 arguments".to_string())
                    })?;
                    let val_code = emit_expr(val, env, Some(&ValueType::String), true, ctx)?;
                    Ok(format!(
                        "RefinelStorage.set(context, {arg_code}, {val_code})"
                    ))
                }
                "storage/remove" => Ok(format!("RefinelStorage.remove(context, {arg_code})")),
                "url/open" => Ok(format!("RefinelUrl.open(context, {arg_code})")),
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
                let callee = kotlin_fn_ref(scope, &f_decl.name, ctx);
                Ok(format!("{callee}({})", call_args.join(", ")))
            } else {
                Err(CompileError::Internal(format!(
                    "unknown function '{name}' cannot be compiled"
                )))
            }
        }
    }
}

fn kotlin_fn_ref(scope: FunctionScope, name: &str, ctx: &EmitCtx<'_>) -> String {
    let ident = kotlin_ident(name);
    match scope {
        FunctionScope::App => {
            if ctx.in_pure_fn.get() && ctx.screen.is_none() {
                ident
            } else {
                format!("RefinelLogic.{ident}")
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
            let shadow_len = ctx.shadow_len();
            let mut body_env = env.clone();
            if let Some(t) = &eff_ty {
                body_env.insert(p.name.as_str(), t.clone());
            }
            ctx.push_shadow(&p.name);
            let body_code = emit_expr_coerced(body, &body_env, expected_ret, ctx);
            ctx.pop_shadow_to(shadow_len);
            let body_code = body_code?;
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
            let callee = kotlin_fn_ref(scope, &f_decl.name, ctx);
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
            let shadow_len = ctx.shadow_len();
            let mut body_env = env.clone();
            if let Some(t) = &t1 {
                body_env.insert(p1.name.as_str(), t.clone());
            }
            if let Some(t) = &t2 {
                body_env.insert(p2.name.as_str(), t.clone());
            }
            ctx.push_shadow(&p1.name);
            ctx.push_shadow(&p2.name);
            let body_code = emit_expr_coerced(body, &body_env, expected_ret, ctx);
            ctx.pop_shadow_to(shadow_len);
            let body_code = body_code?;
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
            let callee = kotlin_fn_ref(scope, &f_decl.name, ctx);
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
        "floor" => {
            let a = emit_expr_coerced(&args[0], env, Some(&ValueType::Float), ctx)?;
            Ok(format!("RefinelRuntime.floor({a})"))
        }
        "ceil" => {
            let a = emit_expr_coerced(&args[0], env, Some(&ValueType::Float), ctx)?;
            Ok(format!("RefinelRuntime.ceil({a})"))
        }
        "round" => {
            let a = emit_expr_coerced(&args[0], env, Some(&ValueType::Float), ctx)?;
            Ok(format!("RefinelRuntime.round({a})"))
        }
        "sqrt" => {
            let a = emit_expr_coerced(&args[0], env, Some(&ValueType::Float), ctx)?;
            Ok(format!("RefinelRuntime.sqrt({a})"))
        }
        "pow" => {
            let base = emit_expr_coerced(&args[0], env, Some(&ValueType::Float), ctx)?;
            let exp = emit_expr_coerced(&args[1], env, Some(&ValueType::Float), ctx)?;
            Ok(format!("RefinelRuntime.pow({base}, {exp})"))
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
        "substring" => {
            let s = emit_expr(&args[0], env, Some(&ValueType::String), true, ctx)?;
            let start = emit_expr(&args[1], env, Some(&ValueType::Int), true, ctx)?;
            let end = emit_expr(&args[2], env, Some(&ValueType::Int), true, ctx)?;
            Ok(format!("RefinelRuntime.substring({s}, {start}, {end})"))
        }
        "index-of" => {
            let s = emit_expr(&args[0], env, Some(&ValueType::String), true, ctx)?;
            let needle = emit_expr(&args[1], env, Some(&ValueType::String), true, ctx)?;
            Ok(format!("RefinelRuntime.indexOf({s}, {needle})"))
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

fn kotlin_raw_ident(raw: &str) -> String {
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
    out
}

fn kotlin_ident(raw: &str) -> String {
    let out = kotlin_raw_ident(raw);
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

fn emit_corner_radii_dp(
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    default_dp: &str,
) -> Result<(String, String, String, String), CompileError> {
    let base_raw = emit_stateful_dp_prop(ctx, node, "radius", env, default_dp)?;
    let base_r = wrap_animated_prop("animateDpAsState", base_raw, node, ctx, env, "radius");
    if !node_has_uneven_radius(node) {
        return Ok((base_r.clone(), base_r.clone(), base_r.clone(), base_r));
    }
    let top_r = if node_has_prop_or_state(node, "radius-top") {
        let raw = emit_stateful_dp_prop(ctx, node, "radius-top", env, &base_r)?;
        wrap_animated_prop("animateDpAsState", raw, node, ctx, env, "radius-top")
    } else {
        base_r.clone()
    };
    let bottom_r = if node_has_prop_or_state(node, "radius-bottom") {
        let raw = emit_stateful_dp_prop(ctx, node, "radius-bottom", env, &base_r)?;
        wrap_animated_prop("animateDpAsState", raw, node, ctx, env, "radius-bottom")
    } else {
        base_r
    };
    let tl = if node_has_prop_or_state(node, "radius-top-left") {
        let raw = emit_stateful_dp_prop(ctx, node, "radius-top-left", env, &top_r)?;
        wrap_animated_prop("animateDpAsState", raw, node, ctx, env, "radius-top-left")
    } else {
        top_r.clone()
    };
    let tr = if node_has_prop_or_state(node, "radius-top-right") {
        let raw = emit_stateful_dp_prop(ctx, node, "radius-top-right", env, &top_r)?;
        wrap_animated_prop("animateDpAsState", raw, node, ctx, env, "radius-top-right")
    } else {
        top_r
    };
    let br = if node_has_prop_or_state(node, "radius-bottom-right") {
        let raw = emit_stateful_dp_prop(ctx, node, "radius-bottom-right", env, &bottom_r)?;
        wrap_animated_prop("animateDpAsState", raw, node, ctx, env, "radius-bottom-right")
    } else {
        bottom_r.clone()
    };
    let bl = if node_has_prop_or_state(node, "radius-bottom-left") {
        let raw = emit_stateful_dp_prop(ctx, node, "radius-bottom-left", env, &bottom_r)?;
        wrap_animated_prop("animateDpAsState", raw, node, ctx, env, "radius-bottom-left")
    } else {
        bottom_r
    };
    Ok((tl, tr, br, bl))
}

fn emit_corner_shape_compose(
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    default_dp: &str,
) -> Result<String, CompileError> {
    if !node_has_uneven_radius(node) {
        let rad_raw = emit_stateful_dp_prop(ctx, node, "radius", env, default_dp)?;
        let rad = wrap_animated_prop("animateDpAsState", rad_raw, node, ctx, env, "radius");
        return Ok(format!("RoundedCornerShape({rad})"));
    }
    let (tl, tr, br, bl) = emit_corner_radii_dp(ctx, node, env, default_dp)?;
    Ok(format!(
        "RoundedCornerShape(topStart = {tl}, topEnd = {tr}, bottomEnd = {br}, bottomStart = {bl})"
    ))
}

fn emit_radial_gradient_draw_kt(
    app: &App,
    grad: &refinel_core::RadialGradient,
    hoisted_colors: &mut Vec<String>,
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
                let var = format!("__gc{}", hoisted_colors.len());
                hoisted_colors.push(format!(
                    "val {var} = RefinelTokens.{}",
                    token_ident(TokenCategory::Color, name)
                ));
                var
            }
        };
        stops.push(format!("{}f to {color_expr}", format_number(pos)));
    }
    Ok(format!(
        "Brush.radialGradient(colorStops = arrayOf({}))",
        stops.join(", ")
    ))
}

fn emit_linear_gradient_draw_kt(
    app: &App,
    grad: &refinel_core::LinearGradient,
    hoisted_colors: &mut Vec<String>,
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
                let var = format!("__gc{}", hoisted_colors.len());
                hoisted_colors.push(format!(
                    "val {var} = RefinelTokens.{}",
                    token_ident(TokenCategory::Color, name)
                ));
                var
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
    append_background_modifiers_with_default_and_shape(
        modifier,
        ctx,
        node,
        env,
        "Color.Transparent",
        None,
    )
}

fn append_background_modifiers_with_default(
    modifier: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    default_bg: &str,
) -> Result<(), CompileError> {
    append_background_modifiers_with_default_and_shape(modifier, ctx, node, env, default_bg, None)
}

fn append_background_modifiers_with_default_and_shape(
    modifier: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    default_bg: &str,
    bg_shape: Option<&str>,
) -> Result<(), CompileError> {
    if node_has_prop_or_state(node, "backdrop-blur") {
        let blur_dp = emit_stateful_dp_prop(ctx, node, "backdrop-blur", env, "0.dp")?;
        if let Some(shape) = bg_shape {
            let _ = write!(
                modifier,
                ".background(if (({blur_dp}).value > 0f) Color.White.copy(alpha = 0.22f) else Color.Transparent, {shape})"
            );
        } else {
            let _ = write!(
                modifier,
                ".background(if (({blur_dp}).value > 0f) Color.White.copy(alpha = 0.22f) else Color.Transparent)"
            );
        }
    }
    if !node_has_prop_or_state(node, "bg") {
        return Ok(());
    }
    let has_gradient = matches!(
        node.prop("bg").map(|p| &p.value),
        Some(PropValue::LinearGradient(_) | PropValue::RadialGradient(_))
    ) || node.states.iter().any(|s| {
        matches!(
            s.prop("bg").map(|p| &p.value),
            Some(PropValue::LinearGradient(_) | PropValue::RadialGradient(_))
        )
    });
    if !has_gradient {
        let bg_raw = emit_stateful_color_prop(ctx, node, "bg", env, default_bg)?;
        let bg_val = wrap_animated_prop("animateColorAsState", bg_raw, node, ctx, env, "bg");
        if let Some(shape) = bg_shape {
            let _ = write!(modifier, ".background({bg_val}, {shape})");
        } else {
            let _ = write!(modifier, ".background({bg_val})");
        }
        return Ok(());
    }
    let mut hoisted_colors = Vec::new();
    let mut emit_draw_stmt = |v: &PropValue| -> Result<String, CompileError> {
        match v {
            PropValue::LinearGradient(grad) => {
                let brush = emit_linear_gradient_draw_kt(ctx.app, grad, &mut hoisted_colors)?;
                if let Some(shape) = bg_shape {
                    Ok(format!(
                        "drawOutline(outline = ({shape}).createOutline(size, layoutDirection, this), brush = {brush})"
                    ))
                } else {
                    Ok(format!("drawRect(brush = {brush})"))
                }
            }
            PropValue::RadialGradient(grad) => {
                let brush = emit_radial_gradient_draw_kt(ctx.app, grad, &mut hoisted_colors)?;
                if let Some(shape) = bg_shape {
                    Ok(format!(
                        "drawOutline(outline = ({shape}).createOutline(size, layoutDirection, this), brush = {brush})"
                    ))
                } else {
                    Ok(format!("drawRect(brush = {brush})"))
                }
            }
            _ => {
                let c = emit_color_prop(ctx.app, v)?;
                let var = format!("__gc{}", hoisted_colors.len());
                hoisted_colors.push(format!("val {var} = {c}"));
                if let Some(shape) = bg_shape {
                    Ok(format!(
                        "drawOutline(outline = ({shape}).createOutline(size, layoutDirection, this), color = {var})"
                    ))
                } else {
                    Ok(format!("drawRect(color = {var})"))
                }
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
        if hoisted_colors.is_empty() {
            let _ = write!(modifier, ".drawBehind {{ {body} }}");
        } else {
            let _ = write!(
                modifier,
                ".let {{ __m -> {}; __m.drawBehind {{ {body} }} }}",
                hoisted_colors.join("; ")
            );
        }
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
            let op_raw = emit_stateful_expr_kt(ctx, node, "opacity", env, base, |v| {
                emit_opacity_float_kt(ctx, v, env)
            })?;
            let op = wrap_animated_prop("animateFloatAsState", op_raw, node, ctx, env, "opacity");
            args.push(format!("alpha = {op}"));
        }
        if has_sc {
            let base = match node.prop("scale") {
                Some(p) => emit_scale_float_kt(ctx, &p.value, env)?,
                None => "1f".to_string(),
            };
            let sc_raw = emit_stateful_expr_kt(ctx, node, "scale", env, base, |v| {
                emit_scale_float_kt(ctx, v, env)
            })?;
            let sc = wrap_animated_prop("animateFloatAsState", sc_raw, node, ctx, env, "scale");
            args.push(format!("scaleX = {sc}"));
            args.push(format!("scaleY = {sc}"));
        }
        if has_rot {
            let base = match node.prop("rotate") {
                Some(p) => emit_float_kt(ctx, &p.value, env)?,
                None => "0f".to_string(),
            };
            let rot_raw = emit_stateful_expr_kt(ctx, node, "rotate", env, base, |v| {
                emit_float_kt(ctx, v, env)
            })?;
            let rot = wrap_animated_prop("animateFloatAsState", rot_raw, node, ctx, env, "rotate");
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

fn compose_vector_icon_call(icon_name: &str, icon_dp: &str, fg: &str) -> String {
    let canonical = refinel_core::canonical_icon_name(icon_name).unwrap_or(icon_name);
    let shapes = refinel_core::resolve_icon_shapes(canonical);
    if shapes.len() == 1 && !shapes[0].filled {
        format!(
            "RefinelVectorIcon(pathData = {}, size = {icon_dp}, color = {fg})",
            kotlin_string_literal(&shapes[0].d)
        )
    } else if !shapes.is_empty() {
        let items: Vec<String> = shapes
            .iter()
            .map(|s| {
                format!(
                    "RefinelIconShape({}, {})",
                    kotlin_string_literal(&s.d),
                    if s.filled { "true" } else { "false" }
                )
            })
            .collect();
        format!(
            "RefinelVectorIcon(shapes = listOf({}), size = {icon_dp}, color = {fg})",
            items.join(", ")
        )
    } else {
        format!("RefinelVectorIcon(pathData = \"\", size = {icon_dp}, color = {fg})")
    }
}

fn compose_icon_expr(icon_name: &str, icon_dp: &str, fg: &str) -> String {
    match compose_material_icon(icon_name) {
        Some(mat_icon) => format!(
            "Icon(Icons.Rounded.{mat_icon}, contentDescription = null, tint = {fg}, modifier = Modifier.size({icon_dp}))"
        ),
        None => compose_vector_icon_call(icon_name, icon_dp, fg),
    }
}

fn emit_compose_text_transform_expr(
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    text_expr: String,
) -> Result<String, CompileError> {
    emit_compose_text_transform_expr_with_parent(ctx, node, None, env, text_expr)
}

fn emit_compose_text_transform_expr_with_parent(
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    parent: Option<&ViewNode>,
    env: &HashMap<&str, ValueType>,
    text_expr: String,
) -> Result<String, CompileError> {
    let source = if node_has_prop_or_state(node, "text-transform") {
        node
    } else if let Some(p) = parent
        && node_has_prop_or_state(p, "text-transform")
    {
        p
    } else {
        return Ok(text_expr);
    };
    let has_state = source.states.iter().any(|s| s.prop("text-transform").is_some());
    if !has_state {
        match prop_keyword(source, "text-transform") {
            Some(mode) if !mode.eq_ignore_ascii_case("none") => {
                return Ok(format!(
                    "refinelApplyTextTransform({text_expr}, {})",
                    kotlin_string_literal(mode)
                ));
            }
            Some(_) => return Ok(text_expr),
            None => {}
        }
    }
    let emit_mode = |v: &PropValue| -> Result<String, CompileError> {
        match v {
            PropValue::Literal(LiteralValue::Keyword(kw)) => {
                Ok(kotlin_string_literal(kw.trim().trim_start_matches(':')))
            }
            PropValue::Literal(LiteralValue::Str(s)) => {
                Ok(kotlin_string_literal(s.trim().trim_start_matches(':')))
            }
            PropValue::Expr { expr, .. } => {
                emit_expr(expr, env, Some(&ValueType::String), true, ctx)
            }
            _ => Ok("\"none\"".to_string()),
        }
    };
    let base = match source.prop("text-transform") {
        Some(p) => emit_mode(&p.value)?,
        None => "\"none\"".to_string(),
    };
    let mode_expr = emit_stateful_expr_kt(ctx, source, "text-transform", env, base, emit_mode)?;
    Ok(format!("refinelApplyTextTransform({text_expr}, {mode_expr})"))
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
    if node_has_prop_or_state(node, "italic") {
        if node.states.is_empty()
            && matches!(
                node.prop("italic").map(|p| &p.value),
                Some(PropValue::Literal(LiteralValue::Bool(true)))
            )
        {
            fields.push("fontStyle = FontStyle.Italic".to_string());
        } else if node.states.is_empty()
            && matches!(
                node.prop("italic").map(|p| &p.value),
                Some(PropValue::Literal(LiteralValue::Bool(false)))
            )
        {
            fields.push("fontStyle = FontStyle.Normal".to_string());
        } else {
            let it = emit_stateful_bool_prop(ctx, node, "italic", env, false)?;
            fields.push(format!(
                "fontStyle = if ({it}) FontStyle.Italic else FontStyle.Normal"
            ));
        }
    }
    if node_has_prop_or_state(node, "tabular-nums") {
        if node.states.is_empty()
            && matches!(
                node.prop("tabular-nums").map(|p| &p.value),
                Some(PropValue::Literal(LiteralValue::Bool(true)))
            )
        {
            fields.push("fontFeatureSettings = \"tnum\"".to_string());
        } else if node.states.is_empty()
            && matches!(
                node.prop("tabular-nums").map(|p| &p.value),
                Some(PropValue::Literal(LiteralValue::Bool(false)))
            )
        {
            // Explicit false literal: no-op
        } else {
            let tn = emit_stateful_bool_prop(ctx, node, "tabular-nums", env, false)?;
            fields.push(format!(
                "fontFeatureSettings = if ({tn}) \"tnum\" else null"
            ));
        }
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
    parent: &ViewNode,
    child: &ViewNode,
    env: &HashMap<&str, ValueType>,
    parent_size: &str,
    parent_fg: &str,
) -> Result<(), CompileError> {
    match child.kind {
        ViewKind::Span => {
            let raw_text_expr = emit_stateful_string_prop(ctx, child, "value", env, "\"\"")?;
            let text_expr =
                emit_compose_text_transform_expr_with_parent(ctx, child, Some(parent), env, raw_text_expr)?;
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
            if node_has_prop_or_state(child, "italic") {
                if child.states.is_empty()
                    && matches!(
                        child.prop("italic").map(|p| &p.value),
                        Some(PropValue::Literal(LiteralValue::Bool(true)))
                    )
                {
                    style_args.push("fontStyle = FontStyle.Italic".to_string());
                } else {
                    let it = emit_stateful_bool_prop(ctx, child, "italic", env, false)?;
                    style_args.push(format!(
                        "fontStyle = if ({it}) FontStyle.Italic else FontStyle.Normal"
                    ));
                }
            }
            if node_has_prop_or_state(child, "tabular-nums") {
                if child.states.is_empty()
                    && matches!(
                        child.prop("tabular-nums").map(|p| &p.value),
                        Some(PropValue::Literal(LiteralValue::Bool(true)))
                    )
                {
                    style_args.push("fontFeatureSettings = \"tnum\"".to_string());
                } else {
                    let tn = emit_stateful_bool_prop(ctx, child, "tabular-nums", env, false)?;
                    style_args.push(format!(
                        "fontFeatureSettings = if ({tn}) \"tnum\" else null"
                    ));
                }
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
                    emit_compose_span_append(buf, ctx, parent, then_child, env, parent_size, parent_fg)?;
                }
                buf.push_str("} ");
                if let Some(else_child) = child.children.get(1) {
                    buf.push_str("else { ");
                    emit_compose_span_append(buf, ctx, parent, else_child, env, parent_size, parent_fg)?;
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
                let shadow_len = ctx.shadow_len();
                let mut loop_env = env.clone();
                if let Some(ValueType::List(elem_ty)) =
                    infer_expr_type(ctx.app, ctx.screen, &fl.items, env, None)
                {
                    loop_env.insert(fl.item_name.as_str(), *elem_ty);
                }
                ctx.push_shadow(&fl.item_name);
                let _ = write!(buf, "for ({item_ident} in {items_code}) {{ ");
                let res =
                    emit_compose_span_append(buf, ctx, parent, body, &loop_env, parent_size, parent_fg);
                ctx.pop_shadow_to(shadow_len);
                res?;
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
        let raw_val = emit_string_prop(ctx, &val_prop.value, env)?;
        let val_code = emit_compose_text_transform_expr(ctx, node, env, raw_val)?;
        let _ = write!(buf, "append({val_code}); ");
    }
    for child in &node.children {
        emit_compose_span_append(&mut buf, ctx, node, child, env, parent_size, parent_fg)?;
    }
    buf.push('}');
    Ok(buf)
}
