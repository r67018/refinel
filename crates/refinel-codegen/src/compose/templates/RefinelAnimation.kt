import androidx.compose.runtime.Composable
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
