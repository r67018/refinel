import android.graphics.BlurMaskFilter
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
