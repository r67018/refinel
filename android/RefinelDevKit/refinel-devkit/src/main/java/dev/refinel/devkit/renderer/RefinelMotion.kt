package dev.refinel.devkit.renderer

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableDoubleStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.unit.dp
import dev.refinel.devkit.animation.RefinelAnimationLoop
import dev.refinel.devkit.animation.RefinelAnimationSpec
import dev.refinel.devkit.protocol.ResolvedPropValue

/**
 * Drives live preview motion with the same keyframe timeline, per-segment cubic-bezier easing,
 * delay, and loop semantics as the reference runtime.
 */
@Composable
internal fun Modifier.refinelMotion(
    props: Map<String, ResolvedPropValue>,
    replayKey: Int = 0,
): Modifier {
    val spec = remember(
        props["animate"],
        props["keyframes"],
        props["duration"],
        props["delay"],
        props["loop"],
        props["easing"],
    ) {
        RefinelAnimationSpec.fromResolvedProps(props)
    }
    if (spec == null) return this
    val triggered = props.containsKey("animate-on")
    return animatedMotion(spec, replayKey, triggered)
}

@Composable
private fun Modifier.animatedMotion(
    spec: RefinelAnimationSpec,
    replayKey: Int,
    triggered: Boolean,
): Modifier {
    val elapsedMs = remember(spec, replayKey) { mutableDoubleStateOf(0.0) }
    LaunchedEffect(spec, replayKey) {
        if (triggered && replayKey == 0) return@LaunchedEffect
        elapsedMs.doubleValue = 0.0
        val startNanos = withFrameNanos { it }
        while (true) {
            val nowNanos = withFrameNanos { it }
            val elapsed = (nowNanos - startNanos) / 1_000_000.0
            elapsedMs.doubleValue = elapsed
            if (spec.loopMode == RefinelAnimationLoop.ONCE && spec.evaluate(elapsed).finished) {
                break
            }
        }
    }
    val frame = if (triggered && replayKey == 0) {
        spec.restingFrame()
    } else {
        spec.evaluate(elapsedMs.doubleValue)
    }
    return this.graphicsLayer {
        alpha = frame.opacity.toFloat().coerceIn(0f, 1f)
        translationX = frame.translateX.dp.toPx()
        translationY = frame.translateY.dp.toPx()
        scaleX = frame.scale.toFloat()
        scaleY = frame.scale.toFloat()
        rotationZ = frame.rotationDeg.toFloat()
    }
}
