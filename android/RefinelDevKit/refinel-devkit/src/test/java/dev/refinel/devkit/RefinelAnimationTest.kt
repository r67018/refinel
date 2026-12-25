package dev.refinel.devkit

import dev.refinel.devkit.animation.RefinelAnimationEasing
import dev.refinel.devkit.animation.RefinelAnimationFrame
import dev.refinel.devkit.animation.RefinelAnimationKeyframe
import dev.refinel.devkit.animation.RefinelAnimationLoop
import dev.refinel.devkit.animation.RefinelAnimationParseException
import dev.refinel.devkit.animation.RefinelAnimationPreset
import dev.refinel.devkit.animation.RefinelAnimationSpec
import dev.refinel.devkit.animation.RefinelCubicBezier
import dev.refinel.devkit.protocol.ResolvedPropValue
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class RefinelAnimationTest {
    private fun props(vararg pairs: Pair<String, ResolvedPropValue>): Map<String, ResolvedPropValue> =
        mapOf(*pairs)

    private fun assertFrame(
        frame: RefinelAnimationFrame,
        opacity: Double,
        finished: Boolean,
        x: Double = 0.0,
        y: Double = 0.0,
        delta: Double = 1e-6,
    ) {
        assertEquals(opacity, frame.opacity, delta)
        assertEquals(x, frame.translateX, delta)
        assertEquals(y, frame.translateY, delta)
        assertEquals(finished, frame.finished)
    }

    // MARK: - Preset Tables

    @Test
    fun presetKeyframesMatchUnifiedCoreModel() {
        assertEquals(
            listOf(
                RefinelAnimationKeyframe(atPercent = 0.0, opacity = 0.0),
                RefinelAnimationKeyframe(atPercent = 100.0, opacity = 1.0),
            ),
            RefinelAnimationSpec.presetKeyframes(RefinelAnimationPreset.FADE_IN),
        )
        assertEquals(
            listOf(
                RefinelAnimationKeyframe(atPercent = 0.0, opacity = 0.0, y = 18.0),
                RefinelAnimationKeyframe(atPercent = 100.0, opacity = 1.0),
            ),
            RefinelAnimationSpec.presetKeyframes(RefinelAnimationPreset.SLIDE_UP),
        )
        assertEquals(
            listOf(
                RefinelAnimationKeyframe(atPercent = 0.0, opacity = 0.0, y = -18.0),
                RefinelAnimationKeyframe(atPercent = 100.0, opacity = 1.0),
            ),
            RefinelAnimationSpec.presetKeyframes(RefinelAnimationPreset.SLIDE_DOWN),
        )
        assertEquals(
            listOf(
                RefinelAnimationKeyframe(atPercent = 0.0, opacity = 0.0, x = 18.0),
                RefinelAnimationKeyframe(atPercent = 100.0, opacity = 1.0),
            ),
            RefinelAnimationSpec.presetKeyframes(RefinelAnimationPreset.SLIDE_LEFT),
        )
        assertEquals(
            listOf(
                RefinelAnimationKeyframe(atPercent = 0.0, opacity = 0.0, x = -18.0),
                RefinelAnimationKeyframe(atPercent = 100.0, opacity = 1.0),
            ),
            RefinelAnimationSpec.presetKeyframes(RefinelAnimationPreset.SLIDE_RIGHT),
        )
        assertEquals(
            listOf(
                RefinelAnimationKeyframe(atPercent = 0.0, opacity = 1.0),
                RefinelAnimationKeyframe(atPercent = 50.0, opacity = 0.55),
                RefinelAnimationKeyframe(atPercent = 100.0, opacity = 1.0),
            ),
            RefinelAnimationSpec.presetKeyframes(RefinelAnimationPreset.PULSE),
        )
        assertEquals(
            listOf(
                RefinelAnimationKeyframe(atPercent = 0.0, opacity = 1.0),
                RefinelAnimationKeyframe(atPercent = 50.0, opacity = 1.0, y = -6.0),
                RefinelAnimationKeyframe(atPercent = 100.0, opacity = 1.0),
            ),
            RefinelAnimationSpec.presetKeyframes(RefinelAnimationPreset.FLOAT),
        )
        assertEquals(
            listOf(
                RefinelAnimationKeyframe(atPercent = 0.0, opacity = 1.0),
                RefinelAnimationKeyframe(atPercent = 50.0, opacity = 0.88, y = -10.0),
                RefinelAnimationKeyframe(atPercent = 100.0, opacity = 1.0),
            ),
            RefinelAnimationSpec.presetKeyframes(RefinelAnimationPreset.BOUNCE),
        )
        assertEquals(
            listOf(
                RefinelAnimationKeyframe(atPercent = 0.0, opacity = 1.0),
                RefinelAnimationKeyframe(atPercent = 25.0, opacity = 1.0, x = -6.0),
                RefinelAnimationKeyframe(atPercent = 75.0, opacity = 1.0, x = 6.0),
                RefinelAnimationKeyframe(atPercent = 100.0, opacity = 1.0),
            ),
            RefinelAnimationSpec.presetKeyframes(RefinelAnimationPreset.SHAKE),
        )
    }

    @Test
    fun presetDefaultsAndResolvedPropsParsing() {
        val expected = listOf(
            Triple(RefinelAnimationPreset.FADE_IN, 340.0, RefinelAnimationLoop.ONCE),
            Triple(RefinelAnimationPreset.SLIDE_UP, 340.0, RefinelAnimationLoop.ONCE),
            Triple(RefinelAnimationPreset.SLIDE_DOWN, 340.0, RefinelAnimationLoop.ONCE),
            Triple(RefinelAnimationPreset.SLIDE_LEFT, 340.0, RefinelAnimationLoop.ONCE),
            Triple(RefinelAnimationPreset.SLIDE_RIGHT, 340.0, RefinelAnimationLoop.ONCE),
            Triple(RefinelAnimationPreset.PULSE, 1400.0, RefinelAnimationLoop.INFINITE),
            Triple(RefinelAnimationPreset.FLOAT, 1400.0, RefinelAnimationLoop.INFINITE),
            Triple(RefinelAnimationPreset.BOUNCE, 1400.0, RefinelAnimationLoop.INFINITE),
            Triple(RefinelAnimationPreset.SHAKE, 420.0, RefinelAnimationLoop.INFINITE),
        )
        for ((preset, duration, loop) in expected) {
            assertEquals(duration, RefinelAnimationSpec.defaultDurationMs(preset), 1e-9)
            assertEquals(loop, RefinelAnimationSpec.defaultLoop(preset))

            val keywordSpec = RefinelAnimationSpec.fromResolvedProps(
                props("animate" to ResolvedPropValue.Keyword(preset.keyword)),
            )
            val stringSpec = RefinelAnimationSpec.fromResolvedProps(
                props("animate" to ResolvedPropValue.Str(":${preset.keyword}")),
            )
            for (spec in listOf(keywordSpec, stringSpec)) {
                assertNotNull(spec)
                val unwrapped = spec!!
                assertEquals(preset, unwrapped.preset)
                assertFalse(unwrapped.isCustom)
                assertEquals(duration, unwrapped.durationMs, 1e-9)
                assertEquals(0.0, unwrapped.delayMs, 1e-9)
                assertEquals(loop, unwrapped.loopMode)
                assertEquals(RefinelAnimationEasing.EASE_OUT, unwrapped.easing)
                assertNull(unwrapped.curve)
                assertTrue(unwrapped.keyframes.isEmpty())
                assertEquals(RefinelAnimationSpec.presetKeyframes(preset), unwrapped.timeline())
                assertEquals("cubic-bezier(0.33, 1, 0.68, 1)", unwrapped.timingFunction())
            }
        }
        assertEquals(10, RefinelAnimationPreset.ALL.size)
        assertEquals(listOf(RefinelAnimationLoop.ONCE, RefinelAnimationLoop.INFINITE, RefinelAnimationLoop.ALTERNATE), RefinelAnimationLoop.ALL)
        assertEquals(
            listOf(
                RefinelAnimationEasing.LINEAR,
                RefinelAnimationEasing.EASE_IN,
                RefinelAnimationEasing.EASE_OUT,
                RefinelAnimationEasing.EASE_IN_OUT,
                RefinelAnimationEasing.SPRING,
            ),
            RefinelAnimationEasing.ALL,
        )
    }

    // MARK: - Easing Curves

    @Test
    fun easingTablesMatchCoreBezierCurves() {
        val expected = listOf(
            RefinelAnimationEasing.LINEAR to RefinelCubicBezier(0.0, 0.0, 1.0, 1.0),
            RefinelAnimationEasing.EASE_IN to RefinelCubicBezier(0.64, 0.0, 0.78, 0.0),
            RefinelAnimationEasing.EASE_OUT to RefinelCubicBezier(0.33, 1.0, 0.68, 1.0),
            RefinelAnimationEasing.EASE_IN_OUT to RefinelCubicBezier(0.65, 0.0, 0.35, 1.0),
            RefinelAnimationEasing.SPRING to RefinelCubicBezier(0.34, 1.56, 0.64, 1.0),
        )
        for ((easing, bezier) in expected) {
            assertEquals(bezier, easing.bezier)
            assertEquals(easing, RefinelAnimationEasing.fromKeyword(easing.keyword))
            assertEquals(easing, RefinelAnimationEasing.fromKeyword(":${easing.keyword}"))
        }
        assertEquals("0 0 1 1", RefinelCubicBezier.LINEAR.encode())
        assertEquals("cubic-bezier(0, 0, 1, 1)", RefinelCubicBezier.LINEAR.css())
        assertEquals("0.33 1 0.68 1", RefinelAnimationEasing.EASE_OUT.bezier.encode())
        assertEquals("cubic-bezier(0.33, 1, 0.68, 1)", RefinelAnimationEasing.EASE_OUT.bezier.css())
        assertEquals("0.34 1.56 0.64 1", RefinelAnimationEasing.SPRING.bezier.encode())

        val linear = RefinelCubicBezier.parse("0 0 1 1")
        assertEquals(0.25, linear.evaluate(0.25), 0.01)
        val out = RefinelCubicBezier.parse("0.33 1 0.68 1")
        assertTrue(out.evaluate(0.5) > 0.5)
        assertEquals(0.0, out.evaluate(0.0), 1e-5)
        assertEquals(1.0, out.evaluate(1.0), 1e-5)
        assertEquals("0.33 1 0.68 1", out.encode())
        assertEquals("cubic-bezier(0.33, 1, 0.68, 1)", out.css())
        val spring = RefinelCubicBezier.parse("cubic-bezier(0.34, 1.56, 0.64, 1)")
        val peak = (0..100).maxOf { spring.evaluate(it / 100.0) }
        assertTrue(peak > 1.02)
        assertEquals(spring.evaluate(0.5), RefinelAnimationEasing.SPRING.evaluate(0.5), 1e-12)
    }

    @Test
    fun cubicBezierParsingValidationAndFormatting() {
        val spaces = RefinelCubicBezier.parse("0.33 1 0.68 1")
        val wrapper = RefinelCubicBezier.parse("cubic-bezier(0.33, 1, 0.68, 1)")
        val spacedWrapper = RefinelCubicBezier.parse("cubic-bezier (0.33, 1, 0.68, 1)")
        val legacyWrapper = RefinelCubicBezier.parse("CubicBezier(0.33, 1, 0.68, 1)")
        val bareCommas = RefinelCubicBezier.parse("0.33, 1, 0.68, 1")
        assertEquals(spaces, wrapper)
        assertEquals(spaces, spacedWrapper)
        assertEquals(spaces, legacyWrapper)
        assertEquals(spaces, bareCommas)

        val invalidCurves = listOf(
            "",
            "   ",
            "1.2 0 0 1",
            "0.2 0 0.4",
            "0.2 3 0.4 1",
            "0.2 -3 0.4 1",
            "cubic-bezier(0.33, 1, 0.68, 1",
            "0.33 1 nope 1",
            "0 0 inf 1",
        )
        for (raw in invalidCurves) {
            assertThrows(RefinelAnimationParseException::class.java) {
                RefinelCubicBezier.parse(raw)
            }
        }
        assertNull(RefinelCubicBezier(0.0, -2.0, 1.0, 2.0).validate())
        assertNotNull(RefinelCubicBezier(1.2, 0.0, 0.0, 1.0).validate())
        assertNotNull(RefinelCubicBezier(0.0, 2.5, 1.0, 1.0).validate())
    }

    // MARK: - Keyframe Parsing

    @Test
    fun keyframesParsingChannelsUnitsAndSeparators() {
        val parsed = RefinelAnimationSpec.parseKeyframes("0% opacity=0 y=18; 100% opacity=100 y=0")
        assertEquals(
            listOf(
                RefinelAnimationKeyframe(atPercent = 0.0, opacity = 0.0, y = 18.0),
                RefinelAnimationKeyframe(atPercent = 100.0, opacity = 1.0),
            ),
            parsed,
        )

        // Channels default to opacity=100 x=0 y=0; a trailing semicolon is ignored.
        assertEquals(
            listOf(
                RefinelAnimationKeyframe(atPercent = 0.0, opacity = 1.0),
                RefinelAnimationKeyframe(atPercent = 100.0, opacity = 1.0),
            ),
            RefinelAnimationSpec.parseKeyframes("0%; 100%; "),
        )

        // Supports %, px, commas, key:value, and whitespace-separated channels.
        val verbose = RefinelAnimationSpec.parseKeyframes(
            "0% opacity=0% x=-12px y=18px; 50% opacity:100, x:0, y:-6; 100% opacity 100 x 12 y 0",
        )
        assertEquals(
            listOf(
                RefinelAnimationKeyframe(atPercent = 0.0, opacity = 0.0, x = -12.0, y = 18.0),
                RefinelAnimationKeyframe(atPercent = 50.0, opacity = 1.0, x = 0.0, y = -6.0),
                RefinelAnimationKeyframe(atPercent = 100.0, opacity = 1.0, x = 12.0, y = 0.0),
            ),
            verbose,
        )

        // Channels are case-insensitive.
        assertEquals(
            listOf(
                RefinelAnimationKeyframe(atPercent = 0.0, opacity = 0.5),
                RefinelAnimationKeyframe(atPercent = 100.0, opacity = 1.0),
            ),
            RefinelAnimationSpec.parseKeyframes("0% Opacity=50; 100% OPACITY=100"),
        )

        // Millisecond suffixes are tolerated on time tokens like core; times remain percentages.
        assertEquals(
            listOf(
                RefinelAnimationKeyframe(atPercent = 0.0, opacity = 0.5),
                RefinelAnimationKeyframe(atPercent = 100.0, opacity = 1.0),
            ),
            RefinelAnimationSpec.parseKeyframes("0ms opacity=50; 100ms opacity=100"),
        )

        // Maximum eight keyframes are supported.
        val maxTimeline = "0% opacity=0; 15% opacity=15; 30% opacity=30; 45% opacity=45; " +
            "60% opacity=60; 75% opacity=75; 90% opacity=90; 100% opacity=100"
        val maxKeyframes = RefinelAnimationSpec.parseKeyframes(maxTimeline)
        assertEquals(8, maxKeyframes.size)
        assertEquals(0.15, maxKeyframes[1].opacity, 1e-9)
        assertEquals(1.0, maxKeyframes[7].opacity, 1e-9)
    }

    @Test
    fun keyframesParsingRejectsInvalidTimelines() {
        val invalid = listOf(
            "",
            "   ",
            "0% opacity=0",
            "50% opacity=0; 100% opacity=100",
            "0% opacity=0; 90% opacity=100",
            "0% opacity=0; 100% opacity=100; 50% opacity=100",
            "0% opacity=0; 50% opacity=100; 50% opacity=100; 100% opacity=100",
            "0% opacity=0; 100% opacity=120",
            "0% opacity=0; 100% opacity=-1",
            "0% x=501; 100% x=0",
            "0% y=-600; 100% y=0",
            "0% opacity=0; ; 100% opacity=100",
            "0% opacity=0; 101% opacity=100",
            "0% skew=10; 100%",
            "0% scale=6; 100%",
            "0% scale=-0.5; 100%",
            "0% opacity=0 opacity=100; 100%",
            "0% opacity=0; 100% opacity=abc",
            "0% y; 100%",
            "0% opacity=0; 10% opacity=10; 20% opacity=20; 30% opacity=30; 40% opacity=40; " +
                "50% opacity=50; 60% opacity=60; 70% opacity=70; 80% opacity=80; 90% opacity=90; 100% opacity=100",
        )
        for (raw in invalid) {
            assertThrows(RefinelAnimationParseException::class.java) {
                RefinelAnimationSpec.parseKeyframes(raw)
            }
        }
    }

    // MARK: - Preset Evaluation

    @Test
    fun presetSpecFromResolvedPropsAndEvaluation() {
        val slideUp = RefinelAnimationSpec.fromResolvedProps(
            props(
                "animate" to ResolvedPropValue.Keyword("slide-up"),
                "duration" to ResolvedPropValue.Number(200.0),
                "delay" to ResolvedPropValue.Number(0.0),
                "loop" to ResolvedPropValue.Keyword("once"),
                "easing" to ResolvedPropValue.Keyword("linear"),
            ),
        )
        assertNotNull(slideUp)
        val spec = slideUp!!
        assertEquals(RefinelAnimationPreset.SLIDE_UP, spec.preset)
        assertEquals(200.0, spec.durationMs, 1e-9)
        assertEquals(RefinelAnimationLoop.ONCE, spec.loopMode)
        assertEquals(RefinelAnimationEasing.LINEAR, spec.easing)
        assertEquals("cubic-bezier(0, 0, 1, 1)", spec.timingFunction())
        assertFrame(spec.evaluate(0.0), opacity = 0.0, y = 18.0, finished = false)
        assertFrame(spec.evaluate(100.0), opacity = 0.5, y = 9.0, finished = false)
        assertFrame(spec.evaluate(200.0), opacity = 1.0, y = 0.0, finished = true)
        assertFrame(spec.evaluate(500.0), opacity = 1.0, y = 0.0, finished = true)

        // Fade-in default easing is ease-out; mid-progress matches the eased curve.
        val fadeIn = RefinelAnimationSpec.fromResolvedProps(
            props("animate" to ResolvedPropValue.Str(":fade-in")),
        )!!
        assertEquals(RefinelAnimationPreset.FADE_IN, fadeIn.preset)
        assertEquals(340.0, fadeIn.durationMs, 1e-9)
        assertEquals(RefinelAnimationEasing.EASE_OUT, fadeIn.easing)
        assertFrame(fadeIn.evaluate(0.0), opacity = 0.0, finished = false)
        val mid = fadeIn.evaluate(170.0)
        assertFrame(mid, opacity = fadeIn.easingCurve.evaluate(0.5), finished = false, delta = 1e-9)
        assertTrue(mid.opacity > 0.5)
        assertFrame(fadeIn.evaluate(340.0), opacity = 1.0, finished = true)

        // Slide directions match core offsets.
        val slideDown = RefinelAnimationSpec.fromResolvedProps(
            props(
                "animate" to ResolvedPropValue.Keyword("slide-down"),
                "duration" to ResolvedPropValue.Number(100.0),
                "easing" to ResolvedPropValue.Keyword("linear"),
            ),
        )!!
        assertFrame(slideDown.evaluate(0.0), opacity = 0.0, y = -18.0, finished = false)
        assertFrame(slideDown.evaluate(100.0), opacity = 1.0, finished = true)
        val slideLeft = RefinelAnimationSpec.fromResolvedProps(
            props(
                "animate" to ResolvedPropValue.Keyword("slide-left"),
                "duration" to ResolvedPropValue.Number(100.0),
                "easing" to ResolvedPropValue.Keyword("linear"),
            ),
        )!!
        assertFrame(slideLeft.evaluate(0.0), opacity = 0.0, x = 18.0, finished = false)
        assertFrame(slideLeft.evaluate(100.0), opacity = 1.0, finished = true)
        val slideRight = RefinelAnimationSpec.fromResolvedProps(
            props(
                "animate" to ResolvedPropValue.Keyword("slide-right"),
                "duration" to ResolvedPropValue.Number(100.0),
                "easing" to ResolvedPropValue.Keyword("linear"),
            ),
        )!!
        assertFrame(slideRight.evaluate(0.0), opacity = 0.0, x = -18.0, finished = false)
        assertFrame(slideRight.evaluate(100.0), opacity = 1.0, finished = true)

        // Explicit loop overrides a continuous preset default.
        val onceFloat = RefinelAnimationSpec.fromResolvedProps(
            props(
                "animate" to ResolvedPropValue.Keyword("float"),
                "loop" to ResolvedPropValue.Keyword("once"),
                "duration" to ResolvedPropValue.Number(1000.0),
                "easing" to ResolvedPropValue.Keyword("linear"),
            ),
        )!!
        assertEquals(RefinelAnimationLoop.ONCE, onceFloat.loopMode)
        assertFrame(onceFloat.evaluate(500.0), opacity = 1.0, y = -6.0, finished = false)
        assertFrame(onceFloat.evaluate(1000.0), opacity = 1.0, y = 0.0, finished = true)

        // Keyframes are ignored when a preset drives the animation.
        val presetWithKeyframes = RefinelAnimationSpec.fromResolvedProps(
            props(
                "animate" to ResolvedPropValue.Keyword("fade-in"),
                "keyframes" to ResolvedPropValue.Str("0% opacity=0; 100% opacity=100"),
            ),
        )!!
        assertFalse(presetWithKeyframes.isCustom)
        assertTrue(presetWithKeyframes.keyframes.isEmpty())
        assertEquals(RefinelAnimationSpec.presetKeyframes(RefinelAnimationPreset.FADE_IN), presetWithKeyframes.timeline())
    }

    @Test
    fun continuousPresetFramesUseKeyframesInsteadOfScale() {
        // Pulse is opacity 100 -> 55 -> 100, not a scale effect.
        val pulse = RefinelAnimationSpec.fromResolvedProps(
            props(
                "animate" to ResolvedPropValue.Keyword("pulse"),
                "easing" to ResolvedPropValue.Keyword("linear"),
            ),
        )!!
        assertEquals(1400.0, pulse.durationMs, 1e-9)
        assertEquals(RefinelAnimationLoop.INFINITE, pulse.loopMode)
        assertFrame(pulse.evaluate(0.0), opacity = 1.0, finished = false)
        assertFrame(pulse.evaluate(350.0), opacity = 0.775, finished = false, delta = 1e-9)
        assertFrame(pulse.evaluate(700.0), opacity = 0.55, finished = false)
        assertFrame(pulse.evaluate(1050.0), opacity = 0.775, finished = false, delta = 1e-9)
        assertFrame(pulse.evaluate(1400.0), opacity = 1.0, finished = false)
        assertFrame(pulse.evaluate(2100.0), opacity = 0.55, finished = false)

        // Float is y 0 -> -6 -> 0.
        val float = RefinelAnimationSpec.fromResolvedProps(
            props(
                "animate" to ResolvedPropValue.Keyword("float"),
                "easing" to ResolvedPropValue.Keyword("linear"),
            ),
        )!!
        assertFrame(float.evaluate(350.0), opacity = 1.0, y = -3.0, finished = false, delta = 1e-9)
        assertFrame(float.evaluate(700.0), opacity = 1.0, y = -6.0, finished = false)
        assertFrame(float.evaluate(1400.0), opacity = 1.0, y = 0.0, finished = false)

        // Bounce is y 0 -> -10 -> 0 with opacity 100 -> 88 -> 100.
        val bounce = RefinelAnimationSpec.fromResolvedProps(
            props(
                "animate" to ResolvedPropValue.Keyword("bounce"),
                "easing" to ResolvedPropValue.Keyword("linear"),
            ),
        )!!
        assertFrame(bounce.evaluate(700.0), opacity = 0.88, y = -10.0, finished = false)
        assertFrame(bounce.evaluate(1400.0), opacity = 1.0, y = 0.0, finished = false)

        // Shake is x 0 -> -6 -> 6 -> 0 over 420 ms.
        val shake = RefinelAnimationSpec.fromResolvedProps(
            props(
                "animate" to ResolvedPropValue.Keyword("shake"),
                "easing" to ResolvedPropValue.Keyword("linear"),
            ),
        )!!
        assertEquals(420.0, shake.durationMs, 1e-9)
        assertEquals(RefinelAnimationLoop.INFINITE, shake.loopMode)
        assertFrame(shake.evaluate(0.0), opacity = 1.0, x = 0.0, finished = false)
        assertFrame(shake.evaluate(105.0), opacity = 1.0, x = -6.0, finished = false)
        assertFrame(shake.evaluate(210.0), opacity = 1.0, x = 0.0, finished = false)
        assertFrame(shake.evaluate(315.0), opacity = 1.0, x = 6.0, finished = false)
        assertFrame(shake.evaluate(420.0), opacity = 1.0, x = 0.0, finished = false)
    }

    // MARK: - Custom Keyframes & Easing

    @Test
    fun customKeyframesFromResolvedProps() {
        val spec = RefinelAnimationSpec.fromResolvedProps(
            props(
                "animate" to ResolvedPropValue.Keyword("custom"),
                "keyframes" to ResolvedPropValue.Str("0% opacity=0 y=18; 50% opacity=100 y=-6; 100% opacity=50 y=0"),
                "duration" to ResolvedPropValue.Number(1000.0),
                "delay" to ResolvedPropValue.Number(0.0),
                "loop" to ResolvedPropValue.Keyword("once"),
                "easing" to ResolvedPropValue.Keyword("linear"),
            ),
        )!!
        assertTrue(spec.isCustom)
        assertNull(spec.preset)
        assertEquals(1000.0, spec.durationMs, 1e-9)
        assertEquals(RefinelAnimationLoop.ONCE, spec.loopMode)
        assertEquals(RefinelAnimationEasing.LINEAR, spec.easing)
        assertNull(spec.curve)
        assertEquals(3, spec.keyframes.size)
        assertEquals(spec.keyframes, spec.timeline())
        assertEquals("cubic-bezier(0, 0, 1, 1)", spec.timingFunction())

        assertFrame(spec.evaluate(0.0), opacity = 0.0, y = 18.0, finished = false)
        assertFrame(spec.evaluate(500.0), opacity = 1.0, y = -6.0, finished = false)
        assertFrame(spec.evaluate(1000.0), opacity = 0.5, y = 0.0, finished = true)
    }

    @Test
    fun customPerSegmentCubicBezierEasing() {
        val spec = RefinelAnimationSpec.fromResolvedProps(
            props(
                "animate" to ResolvedPropValue.Keyword("custom"),
                "keyframes" to ResolvedPropValue.Str("0% opacity=0 y=18; 50% opacity=100 y=-6; 100% opacity=50 y=0"),
                "duration" to ResolvedPropValue.Number(1000.0),
            ),
        )!!
        assertEquals(RefinelAnimationEasing.EASE_OUT, spec.easing)
        assertEquals("cubic-bezier(0.33, 1, 0.68, 1)", spec.timingFunction())

        // Easing is applied independently to each keyframe segment, as in CSS and core.
        val easedHalf = spec.easingCurve.evaluate(0.5)
        assertTrue(easedHalf > 0.5)
        val firstQuarter = spec.evaluate(250.0)
        assertFrame(
            firstQuarter,
            opacity = easedHalf,
            y = 18.0 + (-6.0 - 18.0) * easedHalf,
            finished = false,
            delta = 1e-9,
        )
        val thirdQuarter = spec.evaluate(750.0)
        assertFrame(
            thirdQuarter,
            opacity = 1.0 + (0.5 - 1.0) * easedHalf,
            y = -6.0 + (0.0 - -6.0) * easedHalf,
            finished = false,
            delta = 1e-9,
        )

        // At exact keyframe boundaries the keyframe value is returned without drift.
        assertFrame(spec.evaluate(500.0), opacity = 1.0, y = -6.0, finished = false)
        assertFrame(spec.evaluate(1000.0), opacity = 0.5, y = 0.0, finished = true)
    }

    @Test
    fun customCurveOverridesNamedEasingAndFallsBackSafely() {
        // Mirrors core test `custom_curve_overrides_named_easing`.
        val spec = RefinelAnimationSpec.fromResolvedProps(
            props(
                "animate" to ResolvedPropValue.Keyword("custom"),
                "keyframes" to ResolvedPropValue.Str("0% opacity=0; 100% opacity=100"),
                "duration" to ResolvedPropValue.Number(1000.0),
                "loop" to ResolvedPropValue.Keyword("once"),
                "easing" to ResolvedPropValue.Str("0.64 0 0.78 0"),
            ),
        )!!
        assertEquals(RefinelAnimationEasing.EASE_OUT, spec.easing)
        val curve = spec.curve!!
        assertEquals(RefinelCubicBezier.parse("0.64 0 0.78 0"), curve)
        assertEquals(curve, spec.easingCurve)
        assertEquals("cubic-bezier(0.64, 0, 0.78, 0)", spec.timingFunction())
        val early = spec.evaluate(250.0)
        assertTrue(early.opacity < 0.1)
        assertEquals(curve.evaluate(0.25), early.opacity, 1e-9)
        assertEquals(RefinelAnimationEasing.EASE_IN.evaluate(0.25), early.opacity, 0.05)
        assertFrame(spec.evaluate(1000.0), opacity = 1.0, finished = true)

        // Easing keyword forms accept colon-prefixed values and css() curves.
        val springNamed = RefinelAnimationSpec.fromResolvedProps(
            props(
                "animate" to ResolvedPropValue.Keyword("custom"),
                "keyframes" to ResolvedPropValue.Str("0% opacity=100 x=0; 100% opacity=100 x=100"),
                "duration" to ResolvedPropValue.Number(1000.0),
                "easing" to ResolvedPropValue.Keyword(":spring"),
            ),
        )!!
        assertEquals(RefinelAnimationEasing.SPRING, springNamed.easing)
        assertNull(springNamed.curve)
        assertEquals(RefinelAnimationEasing.SPRING.bezier, springNamed.easingCurve)
        val mid = springNamed.evaluate(500.0)
        assertTrue(mid.translateX > 100.0)
        assertEquals(100.0 * RefinelAnimationEasing.SPRING.evaluate(0.5), mid.translateX, 1e-9)

        val springString = RefinelAnimationSpec.fromResolvedProps(
            props(
                "animate" to ResolvedPropValue.Keyword("custom"),
                "keyframes" to ResolvedPropValue.Str("0% opacity=100 x=0; 100% opacity=100 x=100"),
                "duration" to ResolvedPropValue.Number(1000.0),
                "easing" to ResolvedPropValue.Str("cubic-bezier(0.34, 1.56, 0.64, 1)"),
            ),
        )!!
        assertEquals(RefinelAnimationEasing.SPRING.bezier, springString.curve)
        assertEquals("cubic-bezier(0.34, 1.56, 0.64, 1)", springString.timingFunction())

        // An invalid custom curve falls back to ease-out without discarding the animation.
        val fallback = RefinelAnimationSpec.fromResolvedProps(
            props(
                "animate" to ResolvedPropValue.Keyword("custom"),
                "keyframes" to ResolvedPropValue.Str("0% opacity=0; 100% opacity=100"),
                "duration" to ResolvedPropValue.Number(1000.0),
                "easing" to ResolvedPropValue.Str("not-a-curve"),
            ),
        )!!
        assertEquals(RefinelAnimationEasing.EASE_OUT, fallback.easing)
        assertNull(fallback.curve)
        assertEquals("cubic-bezier(0.33, 1, 0.68, 1)", fallback.timingFunction())
    }

    // MARK: - Delay & Loops

    @Test
    fun delayHoldsFirstKeyframeAndShiftsProgress() {
        val spec = RefinelAnimationSpec.fromResolvedProps(
            props(
                "animate" to ResolvedPropValue.Keyword("custom"),
                "keyframes" to ResolvedPropValue.Str("0% opacity=0 y=18; 100% opacity=100 y=0"),
                "duration" to ResolvedPropValue.Number(1000.0),
                "delay" to ResolvedPropValue.Number(500.0),
                "loop" to ResolvedPropValue.Keyword("once"),
                "easing" to ResolvedPropValue.Keyword("linear"),
            ),
        )!!
        assertFrame(spec.evaluate(0.0), opacity = 0.0, y = 18.0, finished = false)
        assertFrame(spec.evaluate(499.0), opacity = 0.0, y = 18.0, finished = false)
        assertFrame(spec.evaluate(500.0), opacity = 0.0, y = 18.0, finished = false)
        assertFrame(spec.evaluate(1000.0), opacity = 0.5, y = 9.0, finished = false)
        assertFrame(spec.evaluate(1500.0), opacity = 1.0, y = 0.0, finished = true)
        assertFrame(spec.evaluate(1600.0), opacity = 1.0, y = 0.0, finished = true)

        // Delay also shifts infinite loops.
        val delayedPulse = RefinelAnimationSpec.fromResolvedProps(
            props(
                "animate" to ResolvedPropValue.Keyword("pulse"),
                "duration" to ResolvedPropValue.Number(1000.0),
                "delay" to ResolvedPropValue.Number(400.0),
                "easing" to ResolvedPropValue.Keyword("linear"),
            ),
        )!!
        assertFrame(delayedPulse.evaluate(0.0), opacity = 1.0, finished = false)
        assertFrame(delayedPulse.evaluate(400.0), opacity = 1.0, finished = false)
        assertFrame(delayedPulse.evaluate(900.0), opacity = 0.55, finished = false)
        assertFrame(delayedPulse.evaluate(1400.0), opacity = 1.0, finished = false)
        assertFrame(delayedPulse.evaluate(1900.0), opacity = 0.55, finished = false)
    }

    @Test
    fun onceInfiniteAndAlternateLoopModes() {
        fun makeSpec(loop: String): RefinelAnimationSpec = RefinelAnimationSpec.fromResolvedProps(
            props(
                "animate" to ResolvedPropValue.Keyword("custom"),
                "keyframes" to ResolvedPropValue.Str("0% opacity=100 x=0; 100% opacity=100 x=100"),
                "duration" to ResolvedPropValue.Number(1000.0),
                "loop" to ResolvedPropValue.Keyword(loop),
                "easing" to ResolvedPropValue.Keyword("linear"),
            ),
        )!!

        val once = makeSpec("once")
        assertFrame(once.evaluate(0.0), opacity = 1.0, x = 0.0, finished = false)
        assertFrame(once.evaluate(500.0), opacity = 1.0, x = 50.0, finished = false)
        assertFrame(once.evaluate(1000.0), opacity = 1.0, x = 100.0, finished = true)
        assertFrame(once.evaluate(1500.0), opacity = 1.0, x = 100.0, finished = true)

        val infinite = makeSpec("infinite")
        assertFrame(infinite.evaluate(0.0), opacity = 1.0, x = 0.0, finished = false)
        assertFrame(infinite.evaluate(250.0), opacity = 1.0, x = 25.0, finished = false)
        assertFrame(infinite.evaluate(1000.0), opacity = 1.0, x = 0.0, finished = false)
        assertFrame(infinite.evaluate(1250.0), opacity = 1.0, x = 25.0, finished = false)
        assertFrame(infinite.evaluate(2250.0), opacity = 1.0, x = 25.0, finished = false)

        val alternate = makeSpec("alternate")
        assertFrame(alternate.evaluate(0.0), opacity = 1.0, x = 0.0, finished = false)
        assertFrame(alternate.evaluate(250.0), opacity = 1.0, x = 25.0, finished = false)
        assertFrame(alternate.evaluate(1000.0), opacity = 1.0, x = 100.0, finished = false)
        assertFrame(alternate.evaluate(1250.0), opacity = 1.0, x = 75.0, finished = false)
        assertFrame(alternate.evaluate(1500.0), opacity = 1.0, x = 50.0, finished = false)
        assertFrame(alternate.evaluate(2000.0), opacity = 1.0, x = 0.0, finished = false)
        assertFrame(alternate.evaluate(3000.0), opacity = 1.0, x = 100.0, finished = false)
    }

    // MARK: - Invalid Props & Fallbacks

    @Test
    fun invalidOrMissingAnimationPropsReturnNilAndFallbacks() {
        assertNull(RefinelAnimationSpec.fromResolvedProps(emptyMap()))
        assertNull(
            RefinelAnimationSpec.fromResolvedProps(
                props("animate" to ResolvedPropValue.Keyword("none")),
            ),
        )
        assertNull(
            RefinelAnimationSpec.fromResolvedProps(
                props("animate" to ResolvedPropValue.Keyword("custom")),
            ),
        )
        assertNull(
            RefinelAnimationSpec.fromResolvedProps(
                props(
                    "animate" to ResolvedPropValue.Keyword("custom"),
                    "keyframes" to ResolvedPropValue.Str("0% opacity=0; 100% opacity=120"),
                ),
            ),
        )
        assertNull(
            RefinelAnimationSpec.fromResolvedProps(
                props(
                    "animate" to ResolvedPropValue.Str("custom"),
                    "keyframes" to ResolvedPropValue.Str(""),
                ),
            ),
        )

        // Keyframes without :animate are treated as a custom animation like core.
        val keyframesOnly = RefinelAnimationSpec.fromResolvedProps(
            props("keyframes" to ResolvedPropValue.Str("0% opacity=0; 100% opacity=100")),
        )!!
        assertTrue(keyframesOnly.isCustom)
        assertEquals(340.0, keyframesOnly.durationMs, 1e-9)
        assertEquals(RefinelAnimationLoop.ONCE, keyframesOnly.loopMode)
        assertEquals(RefinelAnimationEasing.EASE_OUT, keyframesOnly.easing)
        assertFrame(keyframesOnly.evaluate(0.0), opacity = 0.0, finished = false)
        assertFrame(keyframesOnly.evaluate(340.0), opacity = 1.0, finished = true)

        // Invalid loop falls back to preset/custom defaults.
        val invalidLoop = RefinelAnimationSpec.fromResolvedProps(
            props(
                "animate" to ResolvedPropValue.Keyword("pulse"),
                "loop" to ResolvedPropValue.Keyword("forever"),
            ),
        )!!
        assertEquals(RefinelAnimationLoop.INFINITE, invalidLoop.loopMode)
        val invalidOnceLoop = RefinelAnimationSpec.fromResolvedProps(
            props(
                "animate" to ResolvedPropValue.Keyword("fade-in"),
                "loop" to ResolvedPropValue.Keyword("forever"),
            ),
        )!!
        assertEquals(RefinelAnimationLoop.ONCE, invalidOnceLoop.loopMode)

        // Invalid duration/delay values fall back to core defaults.
        val zeroDuration = RefinelAnimationSpec.fromResolvedProps(
            props(
                "animate" to ResolvedPropValue.Keyword("fade-in"),
                "duration" to ResolvedPropValue.Number(0.0),
                "delay" to ResolvedPropValue.Number(-5.0),
            ),
        )!!
        assertEquals(340.0, zeroDuration.durationMs, 1e-9)
        assertEquals(0.0, zeroDuration.delayMs, 1e-9)
        val shakeDuration = RefinelAnimationSpec.fromResolvedProps(
            props(
                "animate" to ResolvedPropValue.Keyword("shake"),
                "duration" to ResolvedPropValue.Number(-100.0),
            ),
        )!!
        assertEquals(420.0, shakeDuration.durationMs, 1e-9)
        val nonNumericDuration = RefinelAnimationSpec.fromResolvedProps(
            props(
                "animate" to ResolvedPropValue.Keyword("fade-in"),
                "duration" to ResolvedPropValue.Str("500"),
            ),
        )!!
        assertEquals(340.0, nonNumericDuration.durationMs, 1e-9)
    }
    @Test
    fun restingFrameMatchesFinalKeyframe() {
        val slideUp = RefinelAnimationSpec.fromResolvedProps(
            props("animate" to ResolvedPropValue.Keyword("slide-up")),
        )!!
        assertFrame(slideUp.restingFrame(), opacity = 1.0, x = 0.0, y = 0.0, finished = true)
        val custom = RefinelAnimationSpec.fromResolvedProps(
            props(
                "animate" to ResolvedPropValue.Keyword("custom"),
                "keyframes" to ResolvedPropValue.Str("0% opacity=0 y=24; 100% opacity=80 y=-4"),
            ),
        )!!
        assertFrame(custom.restingFrame(), opacity = 0.8, x = 0.0, y = -4.0, finished = true)
    }

}
