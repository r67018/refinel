import Foundation
import RefinelDevKit
import XCTest

final class RefinelAnimationTests: XCTestCase {
    // MARK: - Helpers

    private func props(_ pairs: [(String, ResolvedPropValue)]) -> [String: ResolvedPropValue] {
        Dictionary(uniqueKeysWithValues: pairs)
    }

    private func assertFrame(
        _ frame: RefinelAnimationFrame,
        opacity: Double,
        x: Double = 0.0,
        y: Double = 0.0,
        finished: Bool,
        accuracy: Double = 1e-6,
        file: StaticString = #filePath,
        line: UInt = #line
    ) {
        XCTAssertEqual(frame.opacity, opacity, accuracy: accuracy, file: file, line: line)
        XCTAssertEqual(frame.translateX, x, accuracy: accuracy, file: file, line: line)
        XCTAssertEqual(frame.translateY, y, accuracy: accuracy, file: file, line: line)
        XCTAssertEqual(frame.finished, finished, file: file, line: line)
    }

    // MARK: - Preset Tables

    func testPresetKeyframesMatchUnifiedCoreModel() {
        XCTAssertEqual(
            RefinelAnimationSpec.presetKeyframes(.fadeIn),
            [
                RefinelAnimationKeyframe(atPercent: 0, opacity: 0),
                RefinelAnimationKeyframe(atPercent: 100, opacity: 1)
            ]
        )
        XCTAssertEqual(
            RefinelAnimationSpec.presetKeyframes(.slideUp),
            [
                RefinelAnimationKeyframe(atPercent: 0, opacity: 0, y: 18),
                RefinelAnimationKeyframe(atPercent: 100, opacity: 1)
            ]
        )
        XCTAssertEqual(
            RefinelAnimationSpec.presetKeyframes(.slideDown),
            [
                RefinelAnimationKeyframe(atPercent: 0, opacity: 0, y: -18),
                RefinelAnimationKeyframe(atPercent: 100, opacity: 1)
            ]
        )
        XCTAssertEqual(
            RefinelAnimationSpec.presetKeyframes(.slideLeft),
            [
                RefinelAnimationKeyframe(atPercent: 0, opacity: 0, x: 18),
                RefinelAnimationKeyframe(atPercent: 100, opacity: 1)
            ]
        )
        XCTAssertEqual(
            RefinelAnimationSpec.presetKeyframes(.slideRight),
            [
                RefinelAnimationKeyframe(atPercent: 0, opacity: 0, x: -18),
                RefinelAnimationKeyframe(atPercent: 100, opacity: 1)
            ]
        )
        XCTAssertEqual(
            RefinelAnimationSpec.presetKeyframes(.pulse),
            [
                RefinelAnimationKeyframe(atPercent: 0, opacity: 1),
                RefinelAnimationKeyframe(atPercent: 50, opacity: 0.55),
                RefinelAnimationKeyframe(atPercent: 100, opacity: 1)
            ]
        )
        XCTAssertEqual(
            RefinelAnimationSpec.presetKeyframes(.float),
            [
                RefinelAnimationKeyframe(atPercent: 0, opacity: 1),
                RefinelAnimationKeyframe(atPercent: 50, opacity: 1, y: -6),
                RefinelAnimationKeyframe(atPercent: 100, opacity: 1)
            ]
        )
        XCTAssertEqual(
            RefinelAnimationSpec.presetKeyframes(.bounce),
            [
                RefinelAnimationKeyframe(atPercent: 0, opacity: 1),
                RefinelAnimationKeyframe(atPercent: 50, opacity: 0.88, y: -10),
                RefinelAnimationKeyframe(atPercent: 100, opacity: 1)
            ]
        )
        XCTAssertEqual(
            RefinelAnimationSpec.presetKeyframes(.shake),
            [
                RefinelAnimationKeyframe(atPercent: 0, opacity: 1),
                RefinelAnimationKeyframe(atPercent: 25, opacity: 1, x: -6),
                RefinelAnimationKeyframe(atPercent: 75, opacity: 1, x: 6),
                RefinelAnimationKeyframe(atPercent: 100, opacity: 1)
            ]
        )
    }

    func testPresetDefaultsAndResolvedPropsParsing() {
        let expected: [(RefinelAnimationPreset, Double, RefinelAnimationLoop)] = [
            (.fadeIn, 340, .once),
            (.scaleIn, 340, .once),
            (.slideUp, 340, .once),
            (.slideDown, 340, .once),
            (.slideLeft, 340, .once),
            (.slideRight, 340, .once),
            (.pulse, 1400, .infinite),
            (.float, 1400, .infinite),
            (.bounce, 1400, .infinite),
            (.shake, 420, .infinite)
        ]
        for (preset, duration, loop) in expected {
            XCTAssertEqual(RefinelAnimationSpec.defaultDurationMs(for: preset), duration)
            XCTAssertEqual(RefinelAnimationSpec.defaultLoop(for: preset), loop)

            // Presets arrive over WebSocket as keywords or strings.
            let keywordSpec = RefinelAnimationSpec(resolvedProps: [
                "animate": .keyword(value: preset.keyword)
            ])
            let stringSpec = RefinelAnimationSpec(resolvedProps: [
                "animate": .string(value: ":\(preset.keyword)")
            ])
            for spec in [keywordSpec, stringSpec] {
                let unwrapped = spec
                XCTAssertEqual(unwrapped?.preset, preset)
                XCTAssertEqual(unwrapped?.isCustom, false)
                XCTAssertEqual(unwrapped?.durationMs, duration)
                XCTAssertEqual(unwrapped?.delayMs, 0)
                XCTAssertEqual(unwrapped?.loopMode, loop)
                XCTAssertEqual(unwrapped?.easing, .easeOut)
                XCTAssertNil(unwrapped?.curve)
                XCTAssertEqual(unwrapped?.keyframes, [])
                XCTAssertEqual(unwrapped?.timeline(), RefinelAnimationSpec.presetKeyframes(preset))
                XCTAssertEqual(unwrapped?.timingFunction(), "cubic-bezier(0.33, 1, 0.68, 1)")
            }
        }
        XCTAssertEqual(RefinelAnimationPreset.allCases.count, 10)
        XCTAssertEqual(RefinelAnimationLoop.allCases, [.once, .infinite, .alternate])
        XCTAssertEqual(RefinelAnimationEasing.allCases, [.linear, .easeIn, .easeOut, .easeInOut, .spring])
    }

    // MARK: - Easing Curves

    func testRestingFrameMatchesFinalKeyframe() throws {
        let slideUp = try XCTUnwrap(
            RefinelAnimationSpec(resolvedProps: ["animate": .keyword(value: "slide-up")])
        )
        assertFrame(slideUp.restingFrame, opacity: 1, x: 0, y: 0, finished: true)
        let custom = try XCTUnwrap(
            RefinelAnimationSpec(resolvedProps: [
                "animate": .keyword(value: "custom"),
                "keyframes": .string(value: "0% opacity=0 y=24; 100% opacity=80 y=-4")
            ])
        )
        assertFrame(custom.restingFrame, opacity: 0.8, x: 0, y: -4, finished: true)
    }

    func testEasingTablesMatchCoreBezierCurves() throws {
        let expected: [(RefinelAnimationEasing, RefinelCubicBezier)] = [
            (.linear, RefinelCubicBezier(x1: 0, y1: 0, x2: 1, y2: 1)!),
            (.easeIn, RefinelCubicBezier(x1: 0.64, y1: 0, x2: 0.78, y2: 0)!),
            (.easeOut, RefinelCubicBezier(x1: 0.33, y1: 1, x2: 0.68, y2: 1)!),
            (.easeInOut, RefinelCubicBezier(x1: 0.65, y1: 0, x2: 0.35, y2: 1)!),
            (.spring, RefinelCubicBezier(x1: 0.34, y1: 1.56, x2: 0.64, y2: 1)!)
        ]
        for (easing, bezier) in expected {
            XCTAssertEqual(easing.bezier, bezier)
            XCTAssertEqual(easing.keyword, easing.rawValue)
            XCTAssertEqual(RefinelAnimationEasing(keyword: ":\(easing.keyword)"), easing)
        }
        XCTAssertEqual(RefinelCubicBezier.linear.encode(), "0 0 1 1")
        XCTAssertEqual(RefinelCubicBezier.linear.css(), "cubic-bezier(0, 0, 1, 1)")
        XCTAssertEqual(RefinelAnimationEasing.easeOut.bezier.encode(), "0.33 1 0.68 1")
        XCTAssertEqual(RefinelAnimationEasing.easeOut.bezier.css(), "cubic-bezier(0.33, 1, 0.68, 1)")
        XCTAssertEqual(RefinelAnimationEasing.spring.bezier.encode(), "0.34 1.56 0.64 1")

        // Mirrors core curve expectations.
        let linear = try RefinelCubicBezier.parse("0 0 1 1")
        XCTAssertEqual(linear.evaluate(0.25), 0.25, accuracy: 0.01)
        let out = try RefinelCubicBezier.parse("0.33 1 0.68 1")
        XCTAssertGreaterThan(out.evaluate(0.5), 0.5)
        XCTAssertEqual(out.evaluate(0.0), 0.0, accuracy: 1e-5)
        XCTAssertEqual(out.evaluate(1.0), 1.0, accuracy: 1e-5)
        XCTAssertEqual(out.encode(), "0.33 1 0.68 1")
        XCTAssertEqual(out.css(), "cubic-bezier(0.33, 1, 0.68, 1)")
        let spring = try RefinelCubicBezier.parse("cubic-bezier(0.34, 1.56, 0.64, 1)")
        let peak = (0...100)
            .map { spring.evaluate(Double($0) / 100.0) }
            .max() ?? 0
        XCTAssertGreaterThan(peak, 1.02)
        XCTAssertEqual(RefinelAnimationEasing.spring.evaluate(0.5), spring.evaluate(0.5), accuracy: 1e-12)
    }

    func testCubicBezierParsingValidationAndFormatting() throws {
        let spaces = try RefinelCubicBezier.parse("0.33 1 0.68 1")
        let wrapper = try RefinelCubicBezier.parse("cubic-bezier(0.33, 1, 0.68, 1)")
        let spacedWrapper = try RefinelCubicBezier.parse("cubic-bezier (0.33, 1, 0.68, 1)")
        let legacyWrapper = try RefinelCubicBezier.parse("CubicBezier(0.33, 1, 0.68, 1)")
        let bareCommas = try RefinelCubicBezier.parse("0.33, 1, 0.68, 1")
        XCTAssertEqual(spaces, wrapper)
        XCTAssertEqual(spaces, spacedWrapper)
        XCTAssertEqual(spaces, legacyWrapper)
        XCTAssertEqual(spaces, bareCommas)

        let invalidCurves = [
            "",
            "   ",
            "1.2 0 0 1",
            "0.2 0 0.4",
            "0.2 3 0.4 1",
            "0.2 -3 0.4 1",
            "cubic-bezier(0.33, 1, 0.68, 1",
            "0.33 1 nope 1",
            "nan 0 0 1",
            "0 0 inf 1"
        ]
        for raw in invalidCurves {
            XCTAssertThrowsError(try RefinelCubicBezier.parse(raw), "expected failure for \(raw)")
        }
        XCTAssertNil(RefinelCubicBezier(x1: 1.2, y1: 0, x2: 0, y2: 1))
        XCTAssertNil(RefinelCubicBezier(x1: 0, y1: 2.5, x2: 1, y2: 1))
        XCTAssertNotNil(RefinelCubicBezier(x1: 0, y1: -2, x2: 1, y2: 2))
    }

    // MARK: - Keyframe Parsing

    func testKeyframesParsingChannelsUnitsAndSeparators() throws {
        let parsed = try RefinelAnimationSpec.parseKeyframes("0% opacity=0 y=18; 100% opacity=100 y=0")
        XCTAssertEqual(parsed, [
            RefinelAnimationKeyframe(atPercent: 0, opacity: 0, y: 18),
            RefinelAnimationKeyframe(atPercent: 100, opacity: 1)
        ])

        // Channels default to opacity=100 x=0 y=0; a trailing semicolon is ignored.
        XCTAssertEqual(
            try RefinelAnimationSpec.parseKeyframes("0%; 100%; "),
            [
                RefinelAnimationKeyframe(atPercent: 0, opacity: 1),
                RefinelAnimationKeyframe(atPercent: 100, opacity: 1)
            ]
        )

        // Supports %, px, commas, key:value, and whitespace-separated channels.
        let verbose = try RefinelAnimationSpec.parseKeyframes(
            "0% opacity=0% x=-12px y=18px; 50% opacity:100, x:0, y:-6; 100% opacity 100 x 12 y 0"
        )
        XCTAssertEqual(verbose, [
            RefinelAnimationKeyframe(atPercent: 0, opacity: 0, x: -12, y: 18),
            RefinelAnimationKeyframe(atPercent: 50, opacity: 1, x: 0, y: -6),
            RefinelAnimationKeyframe(atPercent: 100, opacity: 1, x: 12, y: 0)
        ])

        // Channels are case-insensitive.
        let caseInsensitive = try RefinelAnimationSpec.parseKeyframes("0% Opacity=50; 100% OPACITY=100")
        XCTAssertEqual(caseInsensitive, [
            RefinelAnimationKeyframe(atPercent: 0, opacity: 0.5),
            RefinelAnimationKeyframe(atPercent: 100, opacity: 1)
        ])

        // Millisecond suffixes are tolerated on time tokens like core; times remain percentages.
        let millis = try RefinelAnimationSpec.parseKeyframes("0ms opacity=50; 100ms opacity=100")
        XCTAssertEqual(millis, [
            RefinelAnimationKeyframe(atPercent: 0, opacity: 0.5),
            RefinelAnimationKeyframe(atPercent: 100, opacity: 1)
        ])

        // Maximum eight keyframes are supported.
        let maxTimeline = "0% opacity=0; 15% opacity=15; 30% opacity=30; 45% opacity=45; "
            + "60% opacity=60; 75% opacity=75; 90% opacity=90; 100% opacity=100"
        let maxKeyframes = try RefinelAnimationSpec.parseKeyframes(maxTimeline)
        XCTAssertEqual(maxKeyframes.count, 8)
        XCTAssertEqual(maxKeyframes[1].opacity, 0.15, accuracy: 1e-9)
        XCTAssertEqual(maxKeyframes[7].opacity, 1.0, accuracy: 1e-9)
    }

    func testKeyframesParsingRejectsInvalidTimelines() {
        let invalid = [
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
            "0% opacity=0; 10% opacity=10; 20% opacity=20; 30% opacity=30; 40% opacity=40; "
                + "50% opacity=50; 60% opacity=60; 70% opacity=70; 80% opacity=80; 90% opacity=90; 100% opacity=100"
        ]
        for raw in invalid {
            XCTAssertThrowsError(try RefinelAnimationSpec.parseKeyframes(raw), "expected failure for \(raw)")
        }
    }

    // MARK: - Preset Evaluation

    func testPresetSpecFromResolvedPropsAndEvaluation() throws {
        let slideUp = try XCTUnwrap(RefinelAnimationSpec(resolvedProps: props([
            ("animate", .keyword(value: "slide-up")),
            ("duration", .number(value: 200)),
            ("delay", .number(value: 0)),
            ("loop", .keyword(value: "once")),
            ("easing", .keyword(value: "linear"))
        ])))
        XCTAssertEqual(slideUp.preset, .slideUp)
        XCTAssertEqual(slideUp.durationMs, 200)
        XCTAssertEqual(slideUp.loopMode, .once)
        XCTAssertEqual(slideUp.easing, .linear)
        XCTAssertEqual(slideUp.timingFunction(), "cubic-bezier(0, 0, 1, 1)")
        assertFrame(slideUp.evaluate(elapsedMs: 0), opacity: 0, y: 18, finished: false)
        assertFrame(slideUp.evaluate(elapsedMs: 100), opacity: 0.5, y: 9, finished: false)
        assertFrame(slideUp.evaluate(elapsedMs: 200), opacity: 1, y: 0, finished: true)
        assertFrame(slideUp.evaluate(elapsedMs: 500), opacity: 1, y: 0, finished: true)

        // Fade-in default easing is ease-out; mid-progress matches the eased curve.
        let fadeIn = try XCTUnwrap(RefinelAnimationSpec(resolvedProps: props([
            ("animate", .string(value: ":fade-in"))
        ])))
        XCTAssertEqual(fadeIn.preset, .fadeIn)
        XCTAssertEqual(fadeIn.durationMs, 340)
        XCTAssertEqual(fadeIn.easing, .easeOut)
        assertFrame(fadeIn.evaluate(elapsedMs: 0), opacity: 0, finished: false)
        let mid = fadeIn.evaluate(elapsedMs: 170)
        assertFrame(mid, opacity: fadeIn.easingCurve.evaluate(0.5), finished: false, accuracy: 1e-9)
        XCTAssertGreaterThan(mid.opacity, 0.5)
        assertFrame(fadeIn.evaluate(elapsedMs: 340), opacity: 1, finished: true)

        // Slide directions match core offsets.
        let slideDown = try XCTUnwrap(RefinelAnimationSpec(resolvedProps: props([
            ("animate", .keyword(value: "slide-down")),
            ("duration", .number(value: 100)),
            ("easing", .keyword(value: "linear"))
        ])))
        assertFrame(slideDown.evaluate(elapsedMs: 0), opacity: 0, y: -18, finished: false)
        assertFrame(slideDown.evaluate(elapsedMs: 100), opacity: 1, finished: true)
        let slideLeft = try XCTUnwrap(RefinelAnimationSpec(resolvedProps: props([
            ("animate", .keyword(value: "slide-left")),
            ("duration", .number(value: 100)),
            ("easing", .keyword(value: "linear"))
        ])))
        assertFrame(slideLeft.evaluate(elapsedMs: 0), opacity: 0, x: 18, finished: false)
        assertFrame(slideLeft.evaluate(elapsedMs: 100), opacity: 1, finished: true)
        let slideRight = try XCTUnwrap(RefinelAnimationSpec(resolvedProps: props([
            ("animate", .keyword(value: "slide-right")),
            ("duration", .number(value: 100)),
            ("easing", .keyword(value: "linear"))
        ])))
        assertFrame(slideRight.evaluate(elapsedMs: 0), opacity: 0, x: -18, finished: false)
        assertFrame(slideRight.evaluate(elapsedMs: 100), opacity: 1, finished: true)

        // Explicit loop overrides a continuous preset default.
        let onceFloat = try XCTUnwrap(RefinelAnimationSpec(resolvedProps: props([
            ("animate", .keyword(value: "float")),
            ("loop", .keyword(value: "once")),
            ("duration", .number(value: 1000)),
            ("easing", .keyword(value: "linear"))
        ])))
        XCTAssertEqual(onceFloat.loopMode, .once)
        assertFrame(onceFloat.evaluate(elapsedMs: 500), opacity: 1, y: -6, finished: false)
        assertFrame(onceFloat.evaluate(elapsedMs: 1000), opacity: 1, y: 0, finished: true)

        // Keyframes are ignored when a preset drives the animation.
        let presetWithKeyframes = try XCTUnwrap(RefinelAnimationSpec(resolvedProps: props([
            ("animate", .keyword(value: "fade-in")),
            ("keyframes", .string(value: "0% opacity=0; 100% opacity=100"))
        ])))
        XCTAssertFalse(presetWithKeyframes.isCustom)
        XCTAssertEqual(presetWithKeyframes.keyframes, [])
        XCTAssertEqual(presetWithKeyframes.timeline(), RefinelAnimationSpec.presetKeyframes(.fadeIn))
    }

    func testContinuousPresetFramesUseKeyframesInsteadOfScale() throws {
        // Pulse is opacity 100 -> 55 -> 100, not a scale effect.
        let pulse = try XCTUnwrap(RefinelAnimationSpec(resolvedProps: props([
            ("animate", .keyword(value: "pulse")),
            ("easing", .keyword(value: "linear"))
        ])))
        XCTAssertEqual(pulse.durationMs, 1400)
        XCTAssertEqual(pulse.loopMode, .infinite)
        assertFrame(pulse.evaluate(elapsedMs: 0), opacity: 1, finished: false)
        assertFrame(pulse.evaluate(elapsedMs: 350), opacity: 0.775, finished: false, accuracy: 1e-9)
        assertFrame(pulse.evaluate(elapsedMs: 700), opacity: 0.55, finished: false)
        assertFrame(pulse.evaluate(elapsedMs: 1050), opacity: 0.775, finished: false, accuracy: 1e-9)
        assertFrame(pulse.evaluate(elapsedMs: 1400), opacity: 1, finished: false)
        assertFrame(pulse.evaluate(elapsedMs: 2100), opacity: 0.55, finished: false)

        // Float is y 0 -> -6 -> 0.
        let float = try XCTUnwrap(RefinelAnimationSpec(resolvedProps: props([
            ("animate", .keyword(value: "float")),
            ("easing", .keyword(value: "linear"))
        ])))
        assertFrame(float.evaluate(elapsedMs: 350), opacity: 1, y: -3, finished: false, accuracy: 1e-9)
        assertFrame(float.evaluate(elapsedMs: 700), opacity: 1, y: -6, finished: false)
        assertFrame(float.evaluate(elapsedMs: 1400), opacity: 1, y: 0, finished: false)

        // Bounce is y 0 -> -10 -> 0 with opacity 100 -> 88 -> 100.
        let bounce = try XCTUnwrap(RefinelAnimationSpec(resolvedProps: props([
            ("animate", .keyword(value: "bounce")),
            ("easing", .keyword(value: "linear"))
        ])))
        assertFrame(bounce.evaluate(elapsedMs: 700), opacity: 0.88, y: -10, finished: false)
        assertFrame(bounce.evaluate(elapsedMs: 1400), opacity: 1, y: 0, finished: false)

        // Shake is x 0 -> -6 -> 6 -> 0 over 420 ms.
        let shake = try XCTUnwrap(RefinelAnimationSpec(resolvedProps: props([
            ("animate", .keyword(value: "shake")),
            ("easing", .keyword(value: "linear"))
        ])))
        XCTAssertEqual(shake.durationMs, 420)
        XCTAssertEqual(shake.loopMode, .infinite)
        assertFrame(shake.evaluate(elapsedMs: 0), opacity: 1, x: 0, finished: false)
        assertFrame(shake.evaluate(elapsedMs: 105), opacity: 1, x: -6, finished: false)
        assertFrame(shake.evaluate(elapsedMs: 210), opacity: 1, x: 0, finished: false)
        assertFrame(shake.evaluate(elapsedMs: 315), opacity: 1, x: 6, finished: false)
        assertFrame(shake.evaluate(elapsedMs: 420), opacity: 1, x: 0, finished: false)
    }

    // MARK: - Custom Keyframes & Easing

    func testCustomKeyframesFromResolvedProps() throws {
        let spec = try XCTUnwrap(RefinelAnimationSpec(resolvedProps: props([
            ("animate", .keyword(value: "custom")),
            ("keyframes", .string(value: "0% opacity=0 y=18; 50% opacity=100 y=-6; 100% opacity=50 y=0")),
            ("duration", .number(value: 1000)),
            ("delay", .number(value: 0)),
            ("loop", .keyword(value: "once")),
            ("easing", .keyword(value: "linear"))
        ])))
        XCTAssertTrue(spec.isCustom)
        XCTAssertNil(spec.preset)
        XCTAssertEqual(spec.durationMs, 1000)
        XCTAssertEqual(spec.loopMode, .once)
        XCTAssertEqual(spec.easing, .linear)
        XCTAssertNil(spec.curve)
        XCTAssertEqual(spec.keyframes.count, 3)
        XCTAssertEqual(spec.timeline(), spec.keyframes)
        XCTAssertEqual(spec.timingFunction(), "cubic-bezier(0, 0, 1, 1)")

        assertFrame(spec.evaluate(elapsedMs: 0), opacity: 0, y: 18, finished: false)
        assertFrame(spec.evaluate(elapsedMs: 500), opacity: 1, y: -6, finished: false)
        assertFrame(spec.evaluate(elapsedMs: 1000), opacity: 0.5, y: 0, finished: true)
    }

    func testCustomPerSegmentCubicBezierEasing() throws {
        let spec = try XCTUnwrap(RefinelAnimationSpec(resolvedProps: props([
            ("animate", .keyword(value: "custom")),
            ("keyframes", .string(value: "0% opacity=0 y=18; 50% opacity=100 y=-6; 100% opacity=50 y=0")),
            ("duration", .number(value: 1000))
        ])))
        XCTAssertEqual(spec.easing, .easeOut)
        XCTAssertEqual(spec.timingFunction(), "cubic-bezier(0.33, 1, 0.68, 1)")

        // Easing is applied independently to each keyframe segment, as in CSS and core.
        let easedHalf = spec.easingCurve.evaluate(0.5)
        XCTAssertGreaterThan(easedHalf, 0.5)
        let firstQuarter = spec.evaluate(elapsedMs: 250)
        assertFrame(
            firstQuarter,
            opacity: easedHalf,
            y: 18 + (-6 - 18) * easedHalf,
            finished: false,
            accuracy: 1e-9
        )
        let thirdQuarter = spec.evaluate(elapsedMs: 750)
        assertFrame(
            thirdQuarter,
            opacity: 1 + (0.5 - 1) * easedHalf,
            y: -6 + (0 - -6) * easedHalf,
            finished: false,
            accuracy: 1e-9
        )

        // At exact keyframe boundaries the keyframe value is returned without drift.
        assertFrame(spec.evaluate(elapsedMs: 500), opacity: 1, y: -6, finished: false)
        assertFrame(spec.evaluate(elapsedMs: 1000), opacity: 0.5, y: 0, finished: true)
    }

    func testCustomCurveOverridesNamedEasingAndFallsBackSafely() throws {
        // Mirrors core test `custom_curve_overrides_named_easing`.
        let spec = try XCTUnwrap(RefinelAnimationSpec(resolvedProps: props([
            ("animate", .keyword(value: "custom")),
            ("keyframes", .string(value: "0% opacity=0; 100% opacity=100")),
            ("duration", .number(value: 1000)),
            ("loop", .keyword(value: "once")),
            ("easing", .string(value: "0.64 0 0.78 0"))
        ])))
        XCTAssertEqual(spec.easing, .easeOut)
        let curve = try XCTUnwrap(spec.curve)
        XCTAssertEqual(curve, try RefinelCubicBezier.parse("0.64 0 0.78 0"))
        XCTAssertEqual(spec.easingCurve, curve)
        XCTAssertEqual(spec.timingFunction(), "cubic-bezier(0.64, 0, 0.78, 0)")
        let early = spec.evaluate(elapsedMs: 250)
        XCTAssertLessThan(early.opacity, 0.1)
        XCTAssertEqual(early.opacity, curve.evaluate(0.25), accuracy: 1e-9)
        XCTAssertEqual(early.opacity, RefinelAnimationEasing.easeIn.evaluate(0.25), accuracy: 0.05)
        assertFrame(spec.evaluate(elapsedMs: 1000), opacity: 1, finished: true)

        // Easing keyword forms accept colon-prefixed values and css() curves.
        let springNamed = try XCTUnwrap(RefinelAnimationSpec(resolvedProps: props([
            ("animate", .keyword(value: "custom")),
            ("keyframes", .string(value: "0% opacity=100 x=0; 100% opacity=100 x=100")),
            ("duration", .number(value: 1000)),
            ("easing", .keyword(value: ":spring"))
        ])))
        XCTAssertEqual(springNamed.easing, .spring)
        XCTAssertNil(springNamed.curve)
        XCTAssertEqual(springNamed.easingCurve, RefinelAnimationEasing.spring.bezier)
        let mid = springNamed.evaluate(elapsedMs: 500)
        XCTAssertGreaterThan(mid.translateX, 100.0)
        XCTAssertEqual(mid.translateX, 100.0 * RefinelAnimationEasing.spring.evaluate(0.5), accuracy: 1e-9)

        let springString = try XCTUnwrap(RefinelAnimationSpec(resolvedProps: props([
            ("animate", .keyword(value: "custom")),
            ("keyframes", .string(value: "0% opacity=100 x=0; 100% opacity=100 x=100")),
            ("duration", .number(value: 1000)),
            ("easing", .string(value: "cubic-bezier(0.34, 1.56, 0.64, 1)"))
        ])))
        XCTAssertEqual(springString.curve, RefinelAnimationEasing.spring.bezier)
        XCTAssertEqual(springString.timingFunction(), "cubic-bezier(0.34, 1.56, 0.64, 1)")

        // An invalid custom curve falls back to ease-out without discarding the animation.
        let fallback = try XCTUnwrap(RefinelAnimationSpec(resolvedProps: props([
            ("animate", .keyword(value: "custom")),
            ("keyframes", .string(value: "0% opacity=0; 100% opacity=100")),
            ("duration", .number(value: 1000)),
            ("easing", .string(value: "not-a-curve"))
        ])))
        XCTAssertEqual(fallback.easing, .easeOut)
        XCTAssertNil(fallback.curve)
        XCTAssertEqual(fallback.timingFunction(), "cubic-bezier(0.33, 1, 0.68, 1)")
    }

    // MARK: - Delay & Loops

    func testDelayHoldsFirstKeyframeAndShiftsProgress() throws {
        let spec = try XCTUnwrap(RefinelAnimationSpec(resolvedProps: props([
            ("animate", .keyword(value: "custom")),
            ("keyframes", .string(value: "0% opacity=0 y=18; 100% opacity=100 y=0")),
            ("duration", .number(value: 1000)),
            ("delay", .number(value: 500)),
            ("loop", .keyword(value: "once")),
            ("easing", .keyword(value: "linear"))
        ])))
        assertFrame(spec.evaluate(elapsedMs: 0), opacity: 0, y: 18, finished: false)
        assertFrame(spec.evaluate(elapsedMs: 499), opacity: 0, y: 18, finished: false)
        assertFrame(spec.evaluate(elapsedMs: 500), opacity: 0, y: 18, finished: false)
        assertFrame(spec.evaluate(elapsedMs: 1000), opacity: 0.5, y: 9, finished: false)
        assertFrame(spec.evaluate(elapsedMs: 1500), opacity: 1, y: 0, finished: true)
        assertFrame(spec.evaluate(elapsedMs: 1600), opacity: 1, y: 0, finished: true)

        // Delay also shifts infinite loops.
        let delayedPulse = try XCTUnwrap(RefinelAnimationSpec(resolvedProps: props([
            ("animate", .keyword(value: "pulse")),
            ("duration", .number(value: 1000)),
            ("delay", .number(value: 400)),
            ("easing", .keyword(value: "linear"))
        ])))
        assertFrame(delayedPulse.evaluate(elapsedMs: 0), opacity: 1, finished: false)
        assertFrame(delayedPulse.evaluate(elapsedMs: 400), opacity: 1, finished: false)
        assertFrame(delayedPulse.evaluate(elapsedMs: 900), opacity: 0.55, finished: false)
        assertFrame(delayedPulse.evaluate(elapsedMs: 1400), opacity: 1, finished: false)
        assertFrame(delayedPulse.evaluate(elapsedMs: 1900), opacity: 0.55, finished: false)
    }

    func testOnceInfiniteAndAlternateLoopModes() throws {
        func makeSpec(loop: String) throws -> RefinelAnimationSpec {
            try XCTUnwrap(RefinelAnimationSpec(resolvedProps: props([
                ("animate", .keyword(value: "custom")),
                ("keyframes", .string(value: "0% opacity=100 x=0; 100% opacity=100 x=100")),
                ("duration", .number(value: 1000)),
                ("loop", .keyword(value: loop)),
                ("easing", .keyword(value: "linear"))
            ])))
        }

        let once = try makeSpec(loop: "once")
        assertFrame(once.evaluate(elapsedMs: 0), opacity: 1, x: 0, finished: false)
        assertFrame(once.evaluate(elapsedMs: 500), opacity: 1, x: 50, finished: false)
        assertFrame(once.evaluate(elapsedMs: 1000), opacity: 1, x: 100, finished: true)
        assertFrame(once.evaluate(elapsedMs: 1500), opacity: 1, x: 100, finished: true)

        let infinite = try makeSpec(loop: "infinite")
        assertFrame(infinite.evaluate(elapsedMs: 0), opacity: 1, x: 0, finished: false)
        assertFrame(infinite.evaluate(elapsedMs: 250), opacity: 1, x: 25, finished: false)
        assertFrame(infinite.evaluate(elapsedMs: 1000), opacity: 1, x: 0, finished: false)
        assertFrame(infinite.evaluate(elapsedMs: 1250), opacity: 1, x: 25, finished: false)
        assertFrame(infinite.evaluate(elapsedMs: 2250), opacity: 1, x: 25, finished: false)

        let alternate = try makeSpec(loop: "alternate")
        assertFrame(alternate.evaluate(elapsedMs: 0), opacity: 1, x: 0, finished: false)
        assertFrame(alternate.evaluate(elapsedMs: 250), opacity: 1, x: 25, finished: false)
        assertFrame(alternate.evaluate(elapsedMs: 1000), opacity: 1, x: 100, finished: false)
        assertFrame(alternate.evaluate(elapsedMs: 1250), opacity: 1, x: 75, finished: false)
        assertFrame(alternate.evaluate(elapsedMs: 1500), opacity: 1, x: 50, finished: false)
        assertFrame(alternate.evaluate(elapsedMs: 2000), opacity: 1, x: 0, finished: false)
        assertFrame(alternate.evaluate(elapsedMs: 3000), opacity: 1, x: 100, finished: false)
    }

    // MARK: - Invalid Props & Fallbacks

    func testInvalidOrMissingAnimationPropsReturnNilAndFallbacks() throws {
        XCTAssertNil(RefinelAnimationSpec(resolvedProps: [:]))
        XCTAssertNil(RefinelAnimationSpec(resolvedProps: props([
            ("animate", .keyword(value: "none"))
        ])))
        XCTAssertNil(RefinelAnimationSpec(resolvedProps: props([
            ("animate", .keyword(value: "custom"))
        ])))
        XCTAssertNil(RefinelAnimationSpec(resolvedProps: props([
            ("animate", .keyword(value: "custom")),
            ("keyframes", .string(value: "0% opacity=0; 100% opacity=120"))
        ])))
        XCTAssertNil(RefinelAnimationSpec(resolvedProps: props([
            ("animate", .string(value: "custom")),
            ("keyframes", .string(value: ""))
        ])))

        // Keyframes without :animate are treated as a custom animation like core.
        let keyframesOnly = try XCTUnwrap(RefinelAnimationSpec(resolvedProps: props([
            ("keyframes", .string(value: "0% opacity=0; 100% opacity=100"))
        ])))
        XCTAssertTrue(keyframesOnly.isCustom)
        XCTAssertEqual(keyframesOnly.durationMs, 340)
        XCTAssertEqual(keyframesOnly.loopMode, .once)
        XCTAssertEqual(keyframesOnly.easing, .easeOut)
        assertFrame(keyframesOnly.evaluate(elapsedMs: 0), opacity: 0, finished: false)
        assertFrame(keyframesOnly.evaluate(elapsedMs: 340), opacity: 1, finished: true)

        // Invalid loop falls back to preset/custom defaults.
        let invalidLoop = try XCTUnwrap(RefinelAnimationSpec(resolvedProps: props([
            ("animate", .keyword(value: "pulse")),
            ("loop", .keyword(value: "forever"))
        ])))
        XCTAssertEqual(invalidLoop.loopMode, .infinite)
        let invalidOnceLoop = try XCTUnwrap(RefinelAnimationSpec(resolvedProps: props([
            ("animate", .keyword(value: "fade-in")),
            ("loop", .keyword(value: "forever"))
        ])))
        XCTAssertEqual(invalidOnceLoop.loopMode, .once)

        // Invalid duration/delay values fall back to core defaults.
        let zeroDuration = try XCTUnwrap(RefinelAnimationSpec(resolvedProps: props([
            ("animate", .keyword(value: "fade-in")),
            ("duration", .number(value: 0)),
            ("delay", .number(value: -5))
        ])))
        XCTAssertEqual(zeroDuration.durationMs, 340)
        XCTAssertEqual(zeroDuration.delayMs, 0)
        let shakeDuration = try XCTUnwrap(RefinelAnimationSpec(resolvedProps: props([
            ("animate", .keyword(value: "shake")),
            ("duration", .number(value: -100))
        ])))
        XCTAssertEqual(shakeDuration.durationMs, 420)
        let nonNumericDuration = try XCTUnwrap(RefinelAnimationSpec(resolvedProps: props([
            ("animate", .keyword(value: "fade-in")),
            ("duration", .string(value: "500"))
        ])))
        XCTAssertEqual(nonNumericDuration.durationMs, 340)
    }
}
