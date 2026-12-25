package dev.refinel.devkit.animation

import dev.refinel.devkit.protocol.ResolvedPropValue
import java.util.Locale
import kotlin.math.abs
import kotlin.math.floor
import kotlin.math.max
import kotlin.math.min

/** Limits and defaults mirroring the Rust core animation model. */
object RefinelAnimationLimits {
    const val MAX_KEYFRAMES = 8
    const val MIN_KEYFRAMES = 2
    const val MAX_OFFSET_PX = 500.0
    const val MAX_SCALE = 5.0
    const val DEFAULT_DURATION_MS = 340.0
    const val CUSTOM_ANIMATE_KEYWORD = "custom"
}

/** Parse/validation failure for animation props. */
class RefinelAnimationParseException(message: String) : Exception(message)

private fun normalizeAnimationKeyword(raw: String): String =
    raw.trim().trimStart(':').lowercase()

private fun trimmingTrailing(raw: String, suffix: String): String {
    var result = raw
    while (result.endsWith(suffix)) {
        result = result.dropLast(suffix.length)
    }
    return result
}

private fun clampDouble(value: Double, low: Double, high: Double): Double =
    min(max(value, low), high)

// MARK: - Presets

enum class RefinelAnimationPreset(val keyword: String) {
    FADE_IN("fade-in"),
    SCALE_IN("scale-in"),
    SLIDE_UP("slide-up"),
    SLIDE_DOWN("slide-down"),
    SLIDE_LEFT("slide-left"),
    SLIDE_RIGHT("slide-right"),
    PULSE("pulse"),
    FLOAT("float"),
    BOUNCE("bounce"),
    SHAKE("shake");

    /** Continuous presets loop forever by default. */
    val isContinuous: Boolean
        get() = this == PULSE || this == FLOAT || this == BOUNCE || this == SHAKE

    companion object {
        val ALL: List<RefinelAnimationPreset> = entries

        fun fromKeyword(raw: String): RefinelAnimationPreset? {
            val clean = normalizeAnimationKeyword(raw)
            return entries.firstOrNull { it.keyword == clean }
        }
    }
}

// MARK: - Easing

/** A cubic-bezier timing curve with endpoints fixed at (0, 0) and (1, 1). */
data class RefinelCubicBezier(
    val x1: Double,
    val y1: Double,
    val x2: Double,
    val y2: Double,
) {
    fun validate(): String? {
        val values = listOf(x1, y1, x2, y2)
        if (values.any { !it.isFinite() }) {
            return "curve values must be finite numbers"
        }
        if (x1 !in 0.0..1.0 || x2 !in 0.0..1.0) {
            return "curve X control points must be between 0 and 1"
        }
        if (y1 !in -2.0..2.0 || y2 !in -2.0..2.0) {
            return "curve Y control points must be between -2 and 2"
        }
        return null
    }

    /** Evaluates the curve's output progress for an input progress [t]. */
    fun evaluate(t: Double): Double {
        if (!t.isFinite() || t <= 0.0) return 0.0
        if (t >= 1.0) return 1.0
        val u = solveU(t)
        val inv = 1.0 - u
        return 3.0 * inv * inv * u * y1 + 3.0 * inv * u * u * y2 + u * u * u
    }

    private fun sampleX(u: Double): Double {
        val inv = 1.0 - u
        return 3.0 * inv * inv * u * x1 + 3.0 * inv * u * u * x2 + u * u * u
    }

    private fun sampleDX(u: Double): Double {
        val inv = 1.0 - u
        return 3.0 * inv * inv * x1 + 6.0 * inv * u * (x2 - x1) + 3.0 * u * u * (1.0 - x2)
    }

    private fun solveU(targetX: Double): Double {
        var u = targetX
        for (iteration in 0 until 8) {
            val error = sampleX(u) - targetX
            if (abs(error) < 1e-5) {
                return clampDouble(u, 0.0, 1.0)
            }
            val dx = sampleDX(u)
            if (abs(dx) < 1e-6) break
            u -= error / dx
            if (!u.isFinite()) break
            u = clampDouble(u, 0.0, 1.0)
        }
        var low = 0.0
        var high = 1.0
        repeat(24) {
            val mid = 0.5 * (low + high)
            if (sampleX(mid) < targetX) {
                low = mid
            } else {
                high = mid
            }
        }
        return 0.5 * (low + high)
    }

    /** Canonical, source-friendly encoding: `"0.33 1 0.68 1"`. */
    fun encode(): String = listOf(x1, y1, x2, y2).joinToString(" ") { formatDecimal(it, 3) }

    /** CSS `cubic-bezier(...)` representation. */
    fun css(): String = "cubic-bezier(${listOf(x1, y1, x2, y2).joinToString(", ") { formatDecimal(it, 3) }})"

    companion object {
        val LINEAR = RefinelCubicBezier(0.0, 0.0, 1.0, 1.0)

        /** Parses `"x1 y1 x2 y2"` or `"cubic-bezier(x1, y1, x2, y2)"`. */
        fun parse(raw: String): RefinelCubicBezier {
            val trimmed = raw.trim()
            if (trimmed.isEmpty()) {
                throw RefinelAnimationParseException("curve is empty")
            }
            var body = trimmed
            val prefix = listOf("cubic-bezier(", "cubic-bezier (", "CubicBezier(").firstOrNull { body.startsWith(it) }
            if (prefix != null) {
                body = body.removePrefix(prefix)
                if (!body.endsWith(")")) {
                    throw RefinelAnimationParseException("curve is missing a closing ')'")
                }
                body = body.dropLast(1)
            }
            val normalized = body.replace(',', ' ')
            val tokens = normalized.split(Regex("\\s+")).filter { it.isNotEmpty() }
            if (tokens.size != 4) {
                throw RefinelAnimationParseException("curve needs four numbers: x1 y1 x2 y2")
            }
            val numbers = tokens.map { token ->
                token.toDoubleOrNull()
                    ?: throw RefinelAnimationParseException("curve value '$token' is not a number")
            }
            val curve = RefinelCubicBezier(numbers[0], numbers[1], numbers[2], numbers[3])
            curve.validate()?.let { throw RefinelAnimationParseException(it) }
            return curve
        }

        private fun formatDecimal(value: Double, decimals: Int): String {
            var rounded = String.format(Locale.US, "%.${decimals}f", value)
            if (rounded.contains('.')) {
                while (rounded.endsWith("0")) {
                    rounded = rounded.dropLast(1)
                }
                if (rounded.endsWith(".")) {
                    rounded = rounded.dropLast(1)
                }
            }
            return if (rounded.isEmpty() || rounded == "-0") "0" else rounded
        }
    }
}

enum class RefinelAnimationEasing(val keyword: String) {
    LINEAR("linear"),
    EASE_IN("ease-in"),
    EASE_OUT("ease-out"),
    EASE_IN_OUT("ease-in-out"),
    SPRING("spring");

    /** Uniform eased curve shared by the preview runtime and every compiled target. */
    val bezier: RefinelCubicBezier
        get() = when (this) {
            LINEAR -> RefinelCubicBezier.LINEAR
            EASE_IN -> RefinelCubicBezier(0.64, 0.0, 0.78, 0.0)
            EASE_OUT -> RefinelCubicBezier(0.33, 1.0, 0.68, 1.0)
            EASE_IN_OUT -> RefinelCubicBezier(0.65, 0.0, 0.35, 1.0)
            SPRING -> RefinelCubicBezier(0.34, 1.56, 0.64, 1.0)
        }

    fun evaluate(t: Double): Double = bezier.evaluate(t)

    companion object {
        val ALL: List<RefinelAnimationEasing> = entries

        fun fromKeyword(raw: String): RefinelAnimationEasing? {
            val clean = normalizeAnimationKeyword(raw)
            return entries.firstOrNull { it.keyword == clean }
        }
    }
}

enum class RefinelAnimationLoop(val keyword: String) {
    ONCE("once"),
    INFINITE("infinite"),
    ALTERNATE("alternate");

    companion object {
        val ALL: List<RefinelAnimationLoop> = entries

        fun fromKeyword(raw: String): RefinelAnimationLoop? {
            val clean = normalizeAnimationKeyword(raw)
            return entries.firstOrNull { it.keyword == clean }
        }
    }
}

// MARK: - Keyframes & Frames

/**
 * A single keyframe on the normalized timeline.
 *
 * [atPercent] is 0..100, [opacity] is 0..1, and [x]/[y] are point offsets.
 */
data class RefinelAnimationKeyframe(
    val atPercent: Double,
    val opacity: Double = 1.0,
    val x: Double = 0.0,
    val y: Double = 0.0,
    val scale: Double = 1.0,
    val rotate: Double = 0.0,
)

/** Deterministic frame state for live preview rendering. */
data class RefinelAnimationFrame(
    val opacity: Double,
    val translateX: Double,
    val translateY: Double,
    val finished: Boolean,
    val scale: Double = 1.0,
    val rotationDeg: Double = 0.0,
) {
    companion object {
        val IDENTITY = RefinelAnimationFrame(1.0, 0.0, 0.0, true, 1.0, 0.0)
    }
}

// MARK: - Spec

/** Parsed animation specification matching `refinel_core::AnimationSpec`. */
data class RefinelAnimationSpec(
    /** `null` marks a custom keyframe animation. */
    val preset: RefinelAnimationPreset?,
    val durationMs: Double,
    val delayMs: Double,
    val loopMode: RefinelAnimationLoop,
    val easing: RefinelAnimationEasing,
    /** Custom cubic-bezier override; takes precedence over the named [easing] curve. */
    val curve: RefinelCubicBezier?,
    /** Custom keyframes; empty for preset animations. */
    val keyframes: List<RefinelAnimationKeyframe>,
) {
    val isCustom: Boolean
        get() = preset == null

    /** Active keyframe timeline: custom keyframes or the preset's built-in keyframes. */
    fun timeline(): List<RefinelAnimationKeyframe> =
        preset?.let { presetKeyframes(it) } ?: keyframes

    /** Effective eased curve used between keyframes. */
    val easingCurve: RefinelCubicBezier
        get() = curve ?: easing.bezier

    /** CSS `cubic-bezier(...)` timing function for this animation. */
    fun timingFunction(): String = easingCurve.css()

    /** Evaluates the visual frame at [elapsedMs] since the node first appeared. */
    fun evaluate(elapsedMs: Double): RefinelAnimationFrame {
        val duration = max(durationMs, 1.0)
        val delayed = elapsedMs - delayMs
        val frames = timeline()
        if (frames.isEmpty()) return RefinelAnimationFrame.IDENTITY
        val first = frames.first()
        if (delayed < 0.0 || !delayed.isFinite()) {
            return frameFromKeyframe(first, finished = false)
        }
        val raw = delayed / duration
        val (cycleT, finished) = when (loopMode) {
            RefinelAnimationLoop.ONCE -> clampDouble(raw, 0.0, 1.0) to (raw >= 1.0)
            RefinelAnimationLoop.INFINITE -> (raw - floor(raw)) to false
            RefinelAnimationLoop.ALTERNATE -> {
                val wrapped = raw - 2.0 * floor(raw / 2.0)
                (if (wrapped <= 1.0) wrapped else 2.0 - wrapped) to false
            }
        }
        return frameAtProgress(frames, cycleT, finished)
    }

    fun restingFrame(): RefinelAnimationFrame {
        val frames = timeline()
        val last = frames.lastOrNull() ?: return RefinelAnimationFrame.IDENTITY
        return frameFromKeyframe(last, finished = true)
    }

    private fun frameAtProgress(
        frames: List<RefinelAnimationKeyframe>,
        progress: Double,
        finished: Boolean,
    ): RefinelAnimationFrame {
        val percent = clampDouble(progress, 0.0, 1.0) * 100.0
        val first = frames.first()
        val last = frames.last()
        if (percent <= first.atPercent) return frameFromKeyframe(first, finished)
        if (percent >= last.atPercent) return frameFromKeyframe(last, finished)
        var index = 0
        while (index + 1 < frames.size && frames[index + 1].atPercent < percent) {
            index += 1
        }
        val from = frames[index]
        val to = frames[min(index + 1, frames.size - 1)]
        val span = max(to.atPercent - from.atPercent, 1e-6)
        val local = clampDouble((percent - from.atPercent) / span, 0.0, 1.0)
        val eased = easingCurve.evaluate(local)
        return RefinelAnimationFrame(
            opacity = clampDouble(from.opacity + (to.opacity - from.opacity) * eased, 0.0, 1.0),
            translateX = from.x + (to.x - from.x) * eased,
            translateY = from.y + (to.y - from.y) * eased,
            finished = finished,
            scale = from.scale + (to.scale - from.scale) * eased,
            rotationDeg = from.rotate + (to.rotate - from.rotate) * eased,
        )
    }

    private fun frameFromKeyframe(
        keyframe: RefinelAnimationKeyframe,
        finished: Boolean,
    ): RefinelAnimationFrame = RefinelAnimationFrame(
        opacity = clampDouble(keyframe.opacity, 0.0, 1.0),
        translateX = keyframe.x,
        translateY = keyframe.y,
        finished = finished,
        scale = keyframe.scale,
        rotationDeg = keyframe.rotate,
    )

    companion object {
        fun defaultDurationMs(preset: RefinelAnimationPreset): Double = when (preset) {
            RefinelAnimationPreset.SHAKE -> 420.0
            RefinelAnimationPreset.PULSE,
            RefinelAnimationPreset.FLOAT,
            RefinelAnimationPreset.BOUNCE,
            -> 1400.0
            RefinelAnimationPreset.FADE_IN,
            RefinelAnimationPreset.SCALE_IN,
            RefinelAnimationPreset.SLIDE_UP,
            RefinelAnimationPreset.SLIDE_DOWN,
            RefinelAnimationPreset.SLIDE_LEFT,
            RefinelAnimationPreset.SLIDE_RIGHT,
            -> RefinelAnimationLimits.DEFAULT_DURATION_MS
        }

        fun defaultLoop(preset: RefinelAnimationPreset): RefinelAnimationLoop =
            if (preset.isContinuous) RefinelAnimationLoop.INFINITE else RefinelAnimationLoop.ONCE

        /** Keyframes for a built-in preset, shared by preview and preset-to-custom conversion. */
        fun presetKeyframes(preset: RefinelAnimationPreset): List<RefinelAnimationKeyframe> = when (preset) {
            RefinelAnimationPreset.FADE_IN -> listOf(
                RefinelAnimationKeyframe(atPercent = 0.0, opacity = 0.0),
                RefinelAnimationKeyframe(atPercent = 100.0, opacity = 1.0),
            )
            RefinelAnimationPreset.SCALE_IN -> listOf(
                RefinelAnimationKeyframe(atPercent = 0.0, opacity = 0.0, scale = 0.92),
                RefinelAnimationKeyframe(atPercent = 100.0, opacity = 1.0, scale = 1.0),
            )
            RefinelAnimationPreset.SLIDE_UP -> listOf(
                RefinelAnimationKeyframe(atPercent = 0.0, opacity = 0.0, y = 18.0),
                RefinelAnimationKeyframe(atPercent = 100.0, opacity = 1.0),
            )
            RefinelAnimationPreset.SLIDE_DOWN -> listOf(
                RefinelAnimationKeyframe(atPercent = 0.0, opacity = 0.0, y = -18.0),
                RefinelAnimationKeyframe(atPercent = 100.0, opacity = 1.0),
            )
            RefinelAnimationPreset.SLIDE_LEFT -> listOf(
                RefinelAnimationKeyframe(atPercent = 0.0, opacity = 0.0, x = 18.0),
                RefinelAnimationKeyframe(atPercent = 100.0, opacity = 1.0),
            )
            RefinelAnimationPreset.SLIDE_RIGHT -> listOf(
                RefinelAnimationKeyframe(atPercent = 0.0, opacity = 0.0, x = -18.0),
                RefinelAnimationKeyframe(atPercent = 100.0, opacity = 1.0),
            )
            RefinelAnimationPreset.PULSE -> listOf(
                RefinelAnimationKeyframe(atPercent = 0.0, opacity = 1.0),
                RefinelAnimationKeyframe(atPercent = 50.0, opacity = 0.55),
                RefinelAnimationKeyframe(atPercent = 100.0, opacity = 1.0),
            )
            RefinelAnimationPreset.FLOAT -> listOf(
                RefinelAnimationKeyframe(atPercent = 0.0, opacity = 1.0),
                RefinelAnimationKeyframe(atPercent = 50.0, opacity = 1.0, y = -6.0),
                RefinelAnimationKeyframe(atPercent = 100.0, opacity = 1.0),
            )
            RefinelAnimationPreset.BOUNCE -> listOf(
                RefinelAnimationKeyframe(atPercent = 0.0, opacity = 1.0),
                RefinelAnimationKeyframe(atPercent = 50.0, opacity = 0.88, y = -10.0),
                RefinelAnimationKeyframe(atPercent = 100.0, opacity = 1.0),
            )
            RefinelAnimationPreset.SHAKE -> listOf(
                RefinelAnimationKeyframe(atPercent = 0.0, opacity = 1.0),
                RefinelAnimationKeyframe(atPercent = 25.0, opacity = 1.0, x = -6.0),
                RefinelAnimationKeyframe(atPercent = 75.0, opacity = 1.0, x = 6.0),
                RefinelAnimationKeyframe(atPercent = 100.0, opacity = 1.0),
            )
        }

        /** Parses raw keyword/string/numeric values with the same fallbacks as core. */
        fun fromRaw(
            animate: String?,
            keyframes: String? = null,
            durationMs: Double? = null,
            delayMs: Double? = null,
            loop: String? = null,
            easing: String? = null,
        ): RefinelAnimationSpec? {
            val animateClean = animate?.let { normalizeAnimationKeyword(it) }
            val preset: RefinelAnimationPreset? = when {
                animateClean == RefinelAnimationLimits.CUSTOM_ANIMATE_KEYWORD -> null
                animateClean != null -> RefinelAnimationPreset.fromKeyword(animateClean) ?: return null
                keyframes != null -> null
                else -> return null
            }
            val isCustom = preset == null

            var resolvedEasing = RefinelAnimationEasing.EASE_OUT
            var resolvedCurve: RefinelCubicBezier? = null
            if (easing != null && easing.trim().isNotEmpty()) {
                val named = RefinelAnimationEasing.fromKeyword(easing)
                if (named != null) {
                    resolvedEasing = named
                } else {
                    resolvedEasing = RefinelAnimationEasing.EASE_OUT
                    resolvedCurve = runCatching { RefinelCubicBezier.parse(easing) }.getOrNull()
                }
            }

            val resolvedLoop = loop?.let { RefinelAnimationLoop.fromKeyword(it) }
                ?: preset?.let { defaultLoop(it) }
                ?: RefinelAnimationLoop.ONCE
            val fallbackDuration = preset?.let { defaultDurationMs(it) }
                ?: RefinelAnimationLimits.DEFAULT_DURATION_MS
            val resolvedDuration = durationMs?.takeIf { it.isFinite() && it > 0.0 } ?: fallbackDuration
            val resolvedDelay = delayMs?.takeIf { it.isFinite() && it >= 0.0 } ?: 0.0
            val resolvedKeyframes: List<RefinelAnimationKeyframe> = if (isCustom) {
                val raw = keyframes ?: return null
                val parsed = runCatching { parseKeyframes(raw) }.getOrNull() ?: return null
                parsed
            } else {
                emptyList()
            }
            return RefinelAnimationSpec(
                preset = preset,
                durationMs = resolvedDuration,
                delayMs = resolvedDelay,
                loopMode = resolvedLoop,
                easing = resolvedEasing,
                curve = resolvedCurve,
                keyframes = resolvedKeyframes,
            )
        }

        /** Parses an animation spec from resolved live props received over WebSocket. */
        fun fromResolvedProps(props: Map<String, ResolvedPropValue>): RefinelAnimationSpec? {
            fun text(name: String): String? = when (val value = props[name]) {
                is ResolvedPropValue.Keyword -> value.value
                is ResolvedPropValue.Str -> value.value
                else -> null
            }

            fun number(name: String): Double? = (props[name] as? ResolvedPropValue.Number)?.value

            return fromRaw(
                animate = text("animate"),
                keyframes = text("keyframes"),
                durationMs = number("duration"),
                delayMs = number("delay"),
                loop = text("loop"),
                easing = text("easing"),
            )
        }

        /**
         * Parses a keyframe timeline string.
         *
         * Format: `"0% opacity=0 x=0 y=18; 100% opacity=100 x=0 y=0"`.
         * Channels default to `opacity=100 x=0 y=0`. Opacity is a percentage (0-100),
         * offsets are pixels, and times are percentages on the normalized timeline.
         */
        fun parseKeyframes(raw: String): List<RefinelAnimationKeyframe> {
            val trimmed = raw.trim()
            if (trimmed.isEmpty()) {
                throw RefinelAnimationParseException("keyframes cannot be empty")
            }
            val segments = trimmed.split(';').map { it.trim() }
            val lastNonEmpty = segments.indexOfLast { it.isNotEmpty() }
            if (lastNonEmpty < 0) {
                throw RefinelAnimationParseException("keyframes cannot be empty")
            }
            val segmentCount = lastNonEmpty + 1
            val frames = ArrayList<RefinelAnimationKeyframe>(segmentCount)
            for (index in 0 until segmentCount) {
                val segment = segments[index]
                if (segment.isEmpty()) {
                    throw RefinelAnimationParseException("keyframe ${index + 1} is empty")
                }
                val normalized = segment.replace(',', ' ')
                val tokens = normalized.split(Regex("\\s+")).filter { it.isNotEmpty() }
                val timeToken = tokens.firstOrNull()
                    ?: throw RefinelAnimationParseException("keyframe ${index + 1} is empty")
                val timeRaw = trimmingTrailing(trimmingTrailing(timeToken, "%"), "ms").trim()
                val atPercent = timeRaw.toDoubleOrNull()
                    ?: throw RefinelAnimationParseException("keyframe ${index + 1}: '$timeToken' is not a time")
                if (!atPercent.isFinite() || atPercent !in 0.0..100.0) {
                    throw RefinelAnimationParseException("keyframe ${index + 1}: time must be between 0% and 100%")
                }

                var opacity = 1.0
                var x = 0.0
                var y = 0.0
                var scale = 1.0
                var rotate = 0.0
                val seen = BooleanArray(5)
                var position = 1
                while (position < tokens.size) {
                    val token = tokens[position]
                    val key: String
                    val valueToken: String
                    val equalsIndex = token.indexOf('=')
                    val colonIndex = token.indexOf(':')
                    if (equalsIndex >= 0) {
                        key = token.substring(0, equalsIndex)
                        valueToken = token.substring(equalsIndex + 1)
                    } else if (colonIndex >= 0) {
                        key = token.substring(0, colonIndex)
                        valueToken = token.substring(colonIndex + 1)
                    } else {
                        if (position + 1 >= tokens.size) {
                            throw RefinelAnimationParseException("keyframe ${index + 1}: '$token' is missing a value")
                        }
                        position += 1
                        key = token
                        valueToken = tokens[position]
                    }
                    val valueRaw = trimmingTrailing(
                        trimmingTrailing(trimmingTrailing(valueToken.trim(), "%"), "px"),
                        "deg",
                    ).trim()
                    val value = valueRaw.toDoubleOrNull()
                        ?: throw RefinelAnimationParseException(
                            "keyframe ${index + 1}: '$valueToken' is not a number for '$key'"
                        )
                    if (!value.isFinite()) {
                        throw RefinelAnimationParseException("keyframe ${index + 1}: '$key' must be a finite number")
                    }
                    when (key.lowercase()) {
                        "opacity" -> {
                            if (seen[0]) {
                                throw RefinelAnimationParseException("keyframe ${index + 1}: duplicate opacity")
                            }
                            seen[0] = true
                            if (value !in 0.0..100.0) {
                                throw RefinelAnimationParseException(
                                    "keyframe ${index + 1}: opacity must be between 0 and 100"
                                )
                            }
                            opacity = clampDouble(value / 100.0, 0.0, 1.0)
                        }
                        "x" -> {
                            if (seen[1]) {
                                throw RefinelAnimationParseException("keyframe ${index + 1}: duplicate x")
                            }
                            seen[1] = true
                            if (value !in -RefinelAnimationLimits.MAX_OFFSET_PX..RefinelAnimationLimits.MAX_OFFSET_PX) {
                                throw RefinelAnimationParseException("keyframe ${index + 1}: x must be between -500 and 500")
                            }
                            x = value
                        }
                        "y" -> {
                            if (seen[2]) {
                                throw RefinelAnimationParseException("keyframe ${index + 1}: duplicate y")
                            }
                            seen[2] = true
                            if (value !in -RefinelAnimationLimits.MAX_OFFSET_PX..RefinelAnimationLimits.MAX_OFFSET_PX) {
                                throw RefinelAnimationParseException("keyframe ${index + 1}: y must be between -500 and 500")
                            }
                            y = value
                        }
                        "scale" -> {
                            if (seen[3]) {
                                throw RefinelAnimationParseException("keyframe ${index + 1}: duplicate scale")
                            }
                            seen[3] = true
                            if (value !in 0.0..RefinelAnimationLimits.MAX_SCALE) {
                                throw RefinelAnimationParseException(
                                    "keyframe ${index + 1}: scale must be between 0 and ${RefinelAnimationLimits.MAX_SCALE}"
                                )
                            }
                            scale = value
                        }
                        "rotate" -> {
                            if (seen[4]) {
                                throw RefinelAnimationParseException("keyframe ${index + 1}: duplicate rotate")
                            }
                            seen[4] = true
                            rotate = value
                        }
                        else -> throw RefinelAnimationParseException(
                            "keyframe ${index + 1}: unknown channel '${key.lowercase()}' (use opacity, x, y, scale, or rotate)"
                        )
                    }
                    position += 1
                }
                frames.add(
                    RefinelAnimationKeyframe(
                        atPercent = atPercent,
                        opacity = opacity,
                        x = x,
                        y = y,
                        scale = scale,
                        rotate = rotate,
                    ),
                )
            }
            validateKeyframes(frames)
            return frames
        }

        private fun validateKeyframes(keyframes: List<RefinelAnimationKeyframe>) {
            if (keyframes.size < RefinelAnimationLimits.MIN_KEYFRAMES) {
                throw RefinelAnimationParseException(
                    "at least ${RefinelAnimationLimits.MIN_KEYFRAMES} keyframes are required"
                )
            }
            if (keyframes.size > RefinelAnimationLimits.MAX_KEYFRAMES) {
                throw RefinelAnimationParseException(
                    "at most ${RefinelAnimationLimits.MAX_KEYFRAMES} keyframes are supported"
                )
            }
            val first = keyframes.first()
            val last = keyframes.last()
            if (abs(first.atPercent - 0.0) > 1e-3) {
                throw RefinelAnimationParseException("the first keyframe must be at 0%")
            }
            if (abs(last.atPercent - 100.0) > 1e-3) {
                throw RefinelAnimationParseException("the last keyframe must be at 100%")
            }
            for (index in 0 until keyframes.size - 1) {
                if (keyframes[index + 1].atPercent <= keyframes[index].atPercent + 1e-3) {
                    throw RefinelAnimationParseException("keyframe times must be strictly increasing")
                }
            }
            for (keyframe in keyframes) {
                if (!keyframe.atPercent.isFinite() ||
                    !keyframe.opacity.isFinite() ||
                    !keyframe.x.isFinite() ||
                    !keyframe.y.isFinite() ||
                    !keyframe.scale.isFinite() ||
                    !keyframe.rotate.isFinite()
                ) {
                    throw RefinelAnimationParseException("keyframe values must be finite numbers")
                }
                if (keyframe.opacity !in 0.0..1.0) {
                    throw RefinelAnimationParseException("keyframe opacity must be between 0 and 100")
                }
                if (keyframe.x !in -RefinelAnimationLimits.MAX_OFFSET_PX..RefinelAnimationLimits.MAX_OFFSET_PX ||
                    keyframe.y !in -RefinelAnimationLimits.MAX_OFFSET_PX..RefinelAnimationLimits.MAX_OFFSET_PX
                ) {
                    throw RefinelAnimationParseException("keyframe offsets must be between -500 and 500")
                }
                if (keyframe.scale !in 0.0..RefinelAnimationLimits.MAX_SCALE) {
                    throw RefinelAnimationParseException(
                        "keyframe scale must be between 0 and ${RefinelAnimationLimits.MAX_SCALE}"
                    )
                }
            }
        }
    }
}
