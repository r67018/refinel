import Foundation

/// Limits and defaults mirroring the Rust core animation model.
public enum RefinelAnimationLimits {
    public static let maxKeyframes = 8
    public static let minKeyframes = 2
    public static let maxOffsetPx = 500.0
    public static let maxScale = 5.0
    public static let defaultDurationMs = 340.0
    public static let customAnimateKeyword = "custom"
}

/// Human-readable parse/validation failure for animation props.
public struct RefinelAnimationParseError: Error, Equatable, Sendable, CustomStringConvertible {
    public let message: String

    public init(_ message: String) {
        self.message = message
    }

    public var description: String { message }
}

private func normalizeAnimationKeyword(_ raw: String) -> String {
    var cleaned = raw.trimmingCharacters(in: .whitespacesAndNewlines)
    while cleaned.hasPrefix(":") {
        cleaned.removeFirst()
    }
    return cleaned.lowercased()
}

private func trimmingTrailing(_ raw: String, suffix: String) -> String {
    var result = raw
    while result.hasSuffix(suffix) {
        result.removeLast(suffix.count)
    }
    return result
}

private func clamp(_ value: Double, to range: ClosedRange<Double>) -> Double {
    Swift.min(Swift.max(value, range.lowerBound), range.upperBound)
}

// MARK: - Presets

public enum RefinelAnimationPreset: String, CaseIterable, Sendable, Hashable {
    case fadeIn = "fade-in"
    case scaleIn = "scale-in"
    case slideUp = "slide-up"
    case slideDown = "slide-down"
    case slideLeft = "slide-left"
    case slideRight = "slide-right"
    case pulse
    case float
    case bounce
    case shake

    public var keyword: String { rawValue }

    public init?(keyword raw: String) {
        self.init(rawValue: normalizeAnimationKeyword(raw))
    }

    /// Continuous presets loop forever by default.
    public var isContinuous: Bool {
        switch self {
        case .pulse, .float, .bounce, .shake:
            return true
        case .fadeIn, .scaleIn, .slideUp, .slideDown, .slideLeft, .slideRight:
            return false
        }
    }
}

// MARK: - Easing

/// A cubic-bezier timing curve with endpoints fixed at (0, 0) and (1, 1).
public struct RefinelCubicBezier: Sendable, Equatable {
    public let x1: Double
    public let y1: Double
    public let x2: Double
    public let y2: Double

    public static let linear = RefinelCubicBezier(uncheckedX1: 0.0, y1: 0.0, x2: 1.0, y2: 1.0)

    fileprivate init(uncheckedX1 x1: Double, y1: Double, x2: Double, y2: Double) {
        self.x1 = x1
        self.y1 = y1
        self.x2 = x2
        self.y2 = y2
    }

    public init?(x1: Double, y1: Double, x2: Double, y2: Double) {
        guard Self.validationError(x1: x1, y1: y1, x2: x2, y2: y2) == nil else { return nil }
        self.init(uncheckedX1: x1, y1: y1, x2: x2, y2: y2)
    }

    public static func validationError(x1: Double, y1: Double, x2: Double, y2: Double) -> String? {
        let values = [x1, y1, x2, y2]
        if !values.allSatisfy({ $0.isFinite }) {
            return "curve values must be finite numbers"
        }
        if !(0.0...1.0).contains(x1) || !(0.0...1.0).contains(x2) {
            return "curve X control points must be between 0 and 1"
        }
        if !(-2.0...2.0).contains(y1) || !(-2.0...2.0).contains(y2) {
            return "curve Y control points must be between -2 and 2"
        }
        return nil
    }

    /// Parses `"x1 y1 x2 y2"` or `"cubic-bezier(x1, y1, x2, y2)"`.
    public static func parse(_ raw: String) throws -> RefinelCubicBezier {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.isEmpty {
            throw RefinelAnimationParseError("curve is empty")
        }
        var body = trimmed
        for prefix in ["cubic-bezier(", "cubic-bezier (", "CubicBezier("] where body.hasPrefix(prefix) {
            body = String(body.dropFirst(prefix.count))
            guard body.hasSuffix(")") else {
                throw RefinelAnimationParseError("curve is missing a closing ')'")
            }
            body.removeLast()
            break
        }
        let normalized = body.replacingOccurrences(of: ",", with: " ")
        let tokens = normalized.split(whereSeparator: { $0.isWhitespace }).map(String.init)
        guard tokens.count == 4 else {
            throw RefinelAnimationParseError("curve needs four numbers: x1 y1 x2 y2")
        }
        var numbers = [0.0, 0.0, 0.0, 0.0]
        for (index, token) in tokens.enumerated() {
            guard let value = Double(token) else {
                throw RefinelAnimationParseError("curve value '\(token)' is not a number")
            }
            numbers[index] = value
        }
        if let error = validationError(x1: numbers[0], y1: numbers[1], x2: numbers[2], y2: numbers[3]) {
            throw RefinelAnimationParseError(error)
        }
        return RefinelCubicBezier(
            uncheckedX1: numbers[0],
            y1: numbers[1],
            x2: numbers[2],
            y2: numbers[3]
        )
    }

    /// Canonical, source-friendly encoding: `"0.33 1 0.68 1"`.
    public func encode() -> String {
        let parts = [x1, y1, x2, y2].map { Self.formatDecimal($0, decimals: 3) }
        return parts.joined(separator: " ")
    }

    /// CSS `cubic-bezier(...)` representation.
    public func css() -> String {
        let parts = [x1, y1, x2, y2].map { Self.formatDecimal($0, decimals: 3) }
        return "cubic-bezier(\(parts.joined(separator: ", ")))"
    }

    /// Evaluates the curve's output progress for an input progress `t`.
    public func evaluate(_ t: Double) -> Double {
        if !t.isFinite || t <= 0.0 {
            return 0.0
        }
        if t >= 1.0 {
            return 1.0
        }
        let u = solveU(t)
        let inv = 1.0 - u
        return 3.0 * inv * inv * u * y1 + 3.0 * inv * u * u * y2 + u * u * u
    }

    private func sampleX(_ u: Double) -> Double {
        let inv = 1.0 - u
        return 3.0 * inv * inv * u * x1 + 3.0 * inv * u * u * x2 + u * u * u
    }

    private func sampleDX(_ u: Double) -> Double {
        let inv = 1.0 - u
        return 3.0 * inv * inv * x1
            + 6.0 * inv * u * (x2 - x1)
            + 3.0 * u * u * (1.0 - x2)
    }

    private func solveU(_ targetX: Double) -> Double {
        var u = targetX
        for _ in 0..<8 {
            let error = sampleX(u) - targetX
            if abs(error) < 1e-5 {
                return clamp(u, to: 0.0...1.0)
            }
            let dx = sampleDX(u)
            if abs(dx) < 1e-6 {
                break
            }
            u -= error / dx
            if !u.isFinite {
                break
            }
            u = clamp(u, to: 0.0...1.0)
        }
        var low = 0.0
        var high = 1.0
        for _ in 0..<24 {
            let mid = 0.5 * (low + high)
            if sampleX(mid) < targetX {
                low = mid
            } else {
                high = mid
            }
        }
        return 0.5 * (low + high)
    }

    private static func formatDecimal(_ value: Double, decimals: Int) -> String {
        let format = "%.\(decimals)f"
        var rounded = String(
            format: format,
            locale: Locale(identifier: "en_US_POSIX"),
            value
        )
        if rounded.contains(".") {
            while rounded.hasSuffix("0") {
                rounded.removeLast()
            }
            if rounded.hasSuffix(".") {
                rounded.removeLast()
            }
        }
        if rounded.isEmpty || rounded == "-0" {
            return "0"
        }
        return rounded
    }
}

public enum RefinelAnimationEasing: String, CaseIterable, Sendable, Hashable {
    case linear
    case easeIn = "ease-in"
    case easeOut = "ease-out"
    case easeInOut = "ease-in-out"
    case spring

    public var keyword: String { rawValue }

    public init?(keyword raw: String) {
        self.init(rawValue: normalizeAnimationKeyword(raw))
    }

    /// Uniform eased curve shared by the preview runtime and every compiled target.
    public var bezier: RefinelCubicBezier {
        switch self {
        case .linear:
            return .linear
        case .easeIn:
            return RefinelCubicBezier(uncheckedX1: 0.64, y1: 0.0, x2: 0.78, y2: 0.0)
        case .easeOut:
            return RefinelCubicBezier(uncheckedX1: 0.33, y1: 1.0, x2: 0.68, y2: 1.0)
        case .easeInOut:
            return RefinelCubicBezier(uncheckedX1: 0.65, y1: 0.0, x2: 0.35, y2: 1.0)
        case .spring:
            return RefinelCubicBezier(uncheckedX1: 0.34, y1: 1.56, x2: 0.64, y2: 1.0)
        }
    }

    public func evaluate(_ t: Double) -> Double {
        bezier.evaluate(t)
    }
}

public enum RefinelAnimationLoop: String, CaseIterable, Sendable, Hashable {
    case once
    case infinite
    case alternate

    public var keyword: String { rawValue }

    public init?(keyword raw: String) {
        self.init(rawValue: normalizeAnimationKeyword(raw))
    }
}

// MARK: - Keyframes & Frames

/// A single keyframe on the normalized timeline.
///
/// `atPercent` is 0...100, `opacity` is 0...1, and `x`/`y` are point offsets.
public struct RefinelAnimationKeyframe: Sendable, Equatable {
    public let atPercent: Double
    public let opacity: Double
    public let x: Double
    public let y: Double
    public let scale: Double
    public let rotate: Double

    public init(
        atPercent: Double,
        opacity: Double = 1.0,
        x: Double = 0.0,
        y: Double = 0.0,
        scale: Double = 1.0,
        rotate: Double = 0.0
    ) {
        self.atPercent = atPercent
        self.opacity = opacity
        self.x = x
        self.y = y
        self.scale = scale
        self.rotate = rotate
    }
}

/// Deterministic frame state for live preview rendering.
public struct RefinelAnimationFrame: Sendable, Equatable {
    public let opacity: Double
    public let translateX: Double
    public let translateY: Double
    public let scale: Double
    public let rotationDeg: Double
    public let finished: Bool

    public static let identity = RefinelAnimationFrame(
        opacity: 1.0,
        translateX: 0.0,
        translateY: 0.0,
        scale: 1.0,
        rotationDeg: 0.0,
        finished: true
    )

    public init(
        opacity: Double,
        translateX: Double,
        translateY: Double,
        scale: Double = 1.0,
        rotationDeg: Double = 0.0,
        finished: Bool
    ) {
        self.opacity = opacity
        self.translateX = translateX
        self.translateY = translateY
        self.scale = scale
        self.rotationDeg = rotationDeg
        self.finished = finished
    }
}

// MARK: - Spec

/// Parsed animation specification matching `refinel_core::AnimationSpec`.
public struct RefinelAnimationSpec: Sendable, Equatable {
    /// `nil` marks a custom keyframe animation.
    public let preset: RefinelAnimationPreset?
    public let durationMs: Double
    public let delayMs: Double
    public let loopMode: RefinelAnimationLoop
    public let easing: RefinelAnimationEasing
    /// Custom cubic-bezier override; takes precedence over the named `easing` curve.
    public let curve: RefinelCubicBezier?
    /// Custom keyframes; empty for preset animations.
    public let keyframes: [RefinelAnimationKeyframe]

    // MARK: Initializers

    /// Parses raw keyword/string/numeric values with the same fallbacks as core.
    public init?(
        animate: String?,
        keyframes: String? = nil,
        durationMs: Double? = nil,
        delayMs: Double? = nil,
        loop: String? = nil,
        easing: String? = nil
    ) {
        let animateClean = animate.map(normalizeAnimationKeyword)
        let preset: RefinelAnimationPreset?
        switch animateClean {
        case .some(RefinelAnimationLimits.customAnimateKeyword):
            preset = nil
        case .some(let other):
            guard let resolved = RefinelAnimationPreset(keyword: other) else { return nil }
            preset = resolved
        case .none:
            if keyframes != nil {
                preset = nil
            } else {
                return nil
            }
        }
        let isCustom = preset == nil

        var resolvedEasing = RefinelAnimationEasing.easeOut
        var resolvedCurve: RefinelCubicBezier?
        if let easing, !easing.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            if let named = RefinelAnimationEasing(keyword: easing) {
                resolvedEasing = named
            } else if let parsedCurve = try? RefinelCubicBezier.parse(easing) {
                resolvedEasing = .easeOut
                resolvedCurve = parsedCurve
            } else {
                resolvedEasing = .easeOut
                resolvedCurve = nil
            }
        }

        let resolvedLoop = loop.flatMap { RefinelAnimationLoop(keyword: $0) }
            ?? (preset.map(Self.defaultLoop(for:)) ?? .once)
        let fallbackDuration = preset.map(Self.defaultDurationMs(for:)) ?? RefinelAnimationLimits.defaultDurationMs
        let resolvedDuration: Double
        if let durationMs, durationMs.isFinite, durationMs > 0.0 {
            resolvedDuration = durationMs
        } else {
            resolvedDuration = fallbackDuration
        }
        let resolvedDelay: Double
        if let delayMs, delayMs.isFinite, delayMs >= 0.0 {
            resolvedDelay = delayMs
        } else {
            resolvedDelay = 0.0
        }

        var resolvedKeyframes: [RefinelAnimationKeyframe] = []
        if isCustom {
            guard let keyframesRaw = keyframes, let parsed = try? Self.parseKeyframes(keyframesRaw) else {
                return nil
            }
            resolvedKeyframes = parsed
        }

        self.preset = preset
        self.durationMs = resolvedDuration
        self.delayMs = resolvedDelay
        self.loopMode = resolvedLoop
        self.easing = resolvedEasing
        self.curve = resolvedCurve
        self.keyframes = resolvedKeyframes
    }

    /// Parses an animation spec from resolved live props received over WebSocket.
    public init?(resolvedProps props: [String: ResolvedPropValue]) {
        func text(_ name: String) -> String? {
            switch props[name] {
            case .keyword(let value), .string(let value):
                return value
            default:
                return nil
            }
        }
        func number(_ name: String) -> Double? {
            switch props[name] {
            case .number(let value):
                return value
            default:
                return nil
            }
        }
        self.init(
            animate: text("animate"),
            keyframes: text("keyframes"),
            durationMs: number("duration"),
            delayMs: number("delay"),
            loop: text("loop"),
            easing: text("easing")
        )
    }

    // MARK: Preset Tables

    public static func defaultDurationMs(for preset: RefinelAnimationPreset) -> Double {
        switch preset {
        case .shake:
            return 420.0
        case .pulse, .float, .bounce:
            return 1400.0
        case .fadeIn, .scaleIn, .slideUp, .slideDown, .slideLeft, .slideRight:
            return RefinelAnimationLimits.defaultDurationMs
        }
    }

    public static func defaultLoop(for preset: RefinelAnimationPreset) -> RefinelAnimationLoop {
        preset.isContinuous ? .infinite : .once
    }

    /// Keyframes for a built-in preset, shared by preview and preset-to-custom conversion.
    public static func presetKeyframes(_ preset: RefinelAnimationPreset) -> [RefinelAnimationKeyframe] {
        switch preset {
        case .fadeIn:
            return [
                RefinelAnimationKeyframe(atPercent: 0.0, opacity: 0.0),
                RefinelAnimationKeyframe(atPercent: 100.0, opacity: 1.0)
            ]
        case .scaleIn:
            return [
                RefinelAnimationKeyframe(atPercent: 0.0, opacity: 0.0, scale: 0.92),
                RefinelAnimationKeyframe(atPercent: 100.0, opacity: 1.0, scale: 1.0)
            ]
        case .slideUp:
            return [
                RefinelAnimationKeyframe(atPercent: 0.0, opacity: 0.0, y: 18.0),
                RefinelAnimationKeyframe(atPercent: 100.0, opacity: 1.0)
            ]
        case .slideDown:
            return [
                RefinelAnimationKeyframe(atPercent: 0.0, opacity: 0.0, y: -18.0),
                RefinelAnimationKeyframe(atPercent: 100.0, opacity: 1.0)
            ]
        case .slideLeft:
            return [
                RefinelAnimationKeyframe(atPercent: 0.0, opacity: 0.0, x: 18.0),
                RefinelAnimationKeyframe(atPercent: 100.0, opacity: 1.0)
            ]
        case .slideRight:
            return [
                RefinelAnimationKeyframe(atPercent: 0.0, opacity: 0.0, x: -18.0),
                RefinelAnimationKeyframe(atPercent: 100.0, opacity: 1.0)
            ]
        case .pulse:
            return [
                RefinelAnimationKeyframe(atPercent: 0.0, opacity: 1.0),
                RefinelAnimationKeyframe(atPercent: 50.0, opacity: 0.55),
                RefinelAnimationKeyframe(atPercent: 100.0, opacity: 1.0)
            ]
        case .float:
            return [
                RefinelAnimationKeyframe(atPercent: 0.0, opacity: 1.0),
                RefinelAnimationKeyframe(atPercent: 50.0, opacity: 1.0, y: -6.0),
                RefinelAnimationKeyframe(atPercent: 100.0, opacity: 1.0)
            ]
        case .bounce:
            return [
                RefinelAnimationKeyframe(atPercent: 0.0, opacity: 1.0),
                RefinelAnimationKeyframe(atPercent: 50.0, opacity: 0.88, y: -10.0),
                RefinelAnimationKeyframe(atPercent: 100.0, opacity: 1.0)
            ]
        case .shake:
            return [
                RefinelAnimationKeyframe(atPercent: 0.0, opacity: 1.0),
                RefinelAnimationKeyframe(atPercent: 25.0, opacity: 1.0, x: -6.0),
                RefinelAnimationKeyframe(atPercent: 75.0, opacity: 1.0, x: 6.0),
                RefinelAnimationKeyframe(atPercent: 100.0, opacity: 1.0)
            ]
        }
    }

    // MARK: Derived Values

    public var isCustom: Bool { preset == nil }

    /// Active keyframe timeline: custom keyframes or the preset's built-in keyframes.
    public func timeline() -> [RefinelAnimationKeyframe] {
        if let preset {
            return Self.presetKeyframes(preset)
        }
        return keyframes
    }

    /// Effective eased curve used between keyframes.
    public var easingCurve: RefinelCubicBezier {
        curve ?? easing.bezier
    }

    /// CSS `cubic-bezier(...)` timing function for this animation.
    public func timingFunction() -> String {
        easingCurve.css()
    }

    // MARK: Evaluation

    /// Evaluates the visual frame at `elapsedMs` since the node first appeared.
    public func evaluate(elapsedMs: Double) -> RefinelAnimationFrame {
        let duration = Swift.max(durationMs, 1.0)
        let delayed = elapsedMs - delayMs
        let frames = timeline()
        guard let first = frames.first, frames.last != nil else {
            return .identity
        }
        if delayed < 0.0 || !delayed.isFinite {
            return Self.frame(from: first, finished: false)
        }
        let raw = delayed / duration
        let cycleT: Double
        let finished: Bool
        switch loopMode {
        case .once:
            cycleT = clamp(raw, to: 0.0...1.0)
            finished = raw >= 1.0
        case .infinite:
            cycleT = raw - raw.rounded(.down)
            finished = false
        case .alternate:
            let wrapped = raw - 2.0 * (raw / 2.0).rounded(.down)
            cycleT = wrapped <= 1.0 ? wrapped : 2.0 - wrapped
            finished = false
        }
        return frame(atProgress: cycleT, keyframes: frames, finished: finished)
    }

    public var restingFrame: RefinelAnimationFrame {
        guard let last = timeline().last else { return .identity }
        return RefinelAnimationFrame(
            opacity: min(max(last.opacity, 0), 1),
            translateX: last.x,
            translateY: last.y,
            scale: last.scale,
            rotationDeg: last.rotate,
            finished: true
        )
    }

    private func frame(
        atProgress progress: Double,
        keyframes frames: [RefinelAnimationKeyframe],
        finished: Bool
    ) -> RefinelAnimationFrame {
        let percent = clamp(progress, to: 0.0...1.0) * 100.0
        let first = frames[0]
        let last = frames[frames.count - 1]
        if percent <= first.atPercent {
            return Self.frame(from: first, finished: finished)
        }
        if percent >= last.atPercent {
            return Self.frame(from: last, finished: finished)
        }
        var index = 0
        while index + 1 < frames.count && frames[index + 1].atPercent < percent {
            index += 1
        }
        let from = frames[index]
        let to = frames[Swift.min(index + 1, frames.count - 1)]
        let span = Swift.max(to.atPercent - from.atPercent, 1e-6)
        let local = clamp((percent - from.atPercent) / span, to: 0.0...1.0)
        let eased = easingCurve.evaluate(local)
        return RefinelAnimationFrame(
            opacity: clamp(from.opacity + (to.opacity - from.opacity) * eased, to: 0.0...1.0),
            translateX: from.x + (to.x - from.x) * eased,
            translateY: from.y + (to.y - from.y) * eased,
            scale: from.scale + (to.scale - from.scale) * eased,
            rotationDeg: from.rotate + (to.rotate - from.rotate) * eased,
            finished: finished
        )
    }

    private static func frame(from keyframe: RefinelAnimationKeyframe, finished: Bool) -> RefinelAnimationFrame {
        RefinelAnimationFrame(
            opacity: clamp(keyframe.opacity, to: 0.0...1.0),
            translateX: keyframe.x,
            translateY: keyframe.y,
            scale: keyframe.scale,
            rotationDeg: keyframe.rotate,
            finished: finished
        )
    }

    // MARK: Keyframe Parsing

    /// Parses a keyframe timeline string.
    ///
    /// Format: `"0% opacity=0 x=0 y=18; 100% opacity=100 x=0 y=0"`.
    /// Channels default to `opacity=100 x=0 y=0`. Opacity is a percentage (0-100),
    /// offsets are pixels, and times are percentages on the normalized timeline.
    public static func parseKeyframes(_ raw: String) throws -> [RefinelAnimationKeyframe] {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.isEmpty {
            throw RefinelAnimationParseError("keyframes cannot be empty")
        }
        let segments = trimmed
            .split(separator: ";", omittingEmptySubsequences: false)
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
        guard let lastNonEmpty = segments.lastIndex(where: { !$0.isEmpty }) else {
            throw RefinelAnimationParseError("keyframes cannot be empty")
        }
        let segmentCount = lastNonEmpty + 1
        var frames: [RefinelAnimationKeyframe] = []
        frames.reserveCapacity(segmentCount)
        for index in 0..<segmentCount {
            let segment = segments[index]
            if segment.isEmpty {
                throw RefinelAnimationParseError("keyframe \(index + 1) is empty")
            }
            let normalized = segment.replacingOccurrences(of: ",", with: " ")
            let tokens = normalized.split(whereSeparator: { $0.isWhitespace }).map(String.init)
            guard let timeToken = tokens.first else {
                throw RefinelAnimationParseError("keyframe \(index + 1) is empty")
            }
            let timeRaw = trimmingTrailing(trimmingTrailing(timeToken, suffix: "%"), suffix: "ms")
                .trimmingCharacters(in: .whitespacesAndNewlines)
            guard let atPercent = Double(timeRaw) else {
                throw RefinelAnimationParseError("keyframe \(index + 1): '\(timeToken)' is not a time")
            }
            guard atPercent.isFinite, (0.0...100.0).contains(atPercent) else {
                throw RefinelAnimationParseError("keyframe \(index + 1): time must be between 0% and 100%")
            }

            var opacity = 1.0
            var x = 0.0
            var y = 0.0
            var scale = 1.0
            var rotate = 0.0
            var seen = [false, false, false, false, false]
            var position = 1
            while position < tokens.count {
                let token = tokens[position]
                let key: String
                let valueToken: String
                if let equalsIndex = token.firstIndex(of: "=") {
                    key = String(token[..<equalsIndex])
                    valueToken = String(token[token.index(after: equalsIndex)...])
                } else if let colonIndex = token.firstIndex(of: ":") {
                    key = String(token[..<colonIndex])
                    valueToken = String(token[token.index(after: colonIndex)...])
                } else {
                    guard position + 1 < tokens.count else {
                        throw RefinelAnimationParseError("keyframe \(index + 1): '\(token)' is missing a value")
                    }
                    position += 1
                    key = token
                    valueToken = tokens[position]
                }
                let valueRaw = trimmingTrailing(
                    trimmingTrailing(
                        trimmingTrailing(valueToken.trimmingCharacters(in: .whitespacesAndNewlines), suffix: "%"),
                        suffix: "px"
                    ),
                    suffix: "deg"
                ).trimmingCharacters(in: .whitespacesAndNewlines)
                guard let value = Double(valueRaw) else {
                    throw RefinelAnimationParseError(
                        "keyframe \(index + 1): '\(valueToken)' is not a number for '\(key)'"
                    )
                }
                guard value.isFinite else {
                    throw RefinelAnimationParseError("keyframe \(index + 1): '\(key)' must be a finite number")
                }
                switch key.lowercased() {
                case "opacity":
                    if seen[0] {
                        throw RefinelAnimationParseError("keyframe \(index + 1): duplicate opacity")
                    }
                    seen[0] = true
                    guard (0.0...100.0).contains(value) else {
                        throw RefinelAnimationParseError("keyframe \(index + 1): opacity must be between 0 and 100")
                    }
                    opacity = clamp(value / 100.0, to: 0.0...1.0)
                case "x":
                    if seen[1] {
                        throw RefinelAnimationParseError("keyframe \(index + 1): duplicate x")
                    }
                    seen[1] = true
                    guard (-RefinelAnimationLimits.maxOffsetPx...RefinelAnimationLimits.maxOffsetPx).contains(value) else {
                        throw RefinelAnimationParseError("keyframe \(index + 1): x must be between -500 and 500")
                    }
                    x = value
                case "y":
                    if seen[2] {
                        throw RefinelAnimationParseError("keyframe \(index + 1): duplicate y")
                    }
                    seen[2] = true
                    guard (-RefinelAnimationLimits.maxOffsetPx...RefinelAnimationLimits.maxOffsetPx).contains(value) else {
                        throw RefinelAnimationParseError("keyframe \(index + 1): y must be between -500 and 500")
                    }
                    y = value
                case "scale":
                    if seen[3] {
                        throw RefinelAnimationParseError("keyframe \(index + 1): duplicate scale")
                    }
                    seen[3] = true
                    guard (0.0...RefinelAnimationLimits.maxScale).contains(value) else {
                        throw RefinelAnimationParseError(
                            "keyframe \(index + 1): scale must be between 0 and \(RefinelAnimationLimits.maxScale)"
                        )
                    }
                    scale = value
                case "rotate":
                    if seen[4] {
                        throw RefinelAnimationParseError("keyframe \(index + 1): duplicate rotate")
                    }
                    seen[4] = true
                    rotate = value
                default:
                    throw RefinelAnimationParseError(
                        "keyframe \(index + 1): unknown channel '\(key.lowercased())' (use opacity, x, y, scale, or rotate)"
                    )
                }
                position += 1
            }
            frames.append(
                RefinelAnimationKeyframe(
                    atPercent: atPercent,
                    opacity: opacity,
                    x: x,
                    y: y,
                    scale: scale,
                    rotate: rotate
                )
            )
        }
        try validateKeyframes(frames)
        return frames
    }

    private static func validateKeyframes(_ keyframes: [RefinelAnimationKeyframe]) throws {
        if keyframes.count < RefinelAnimationLimits.minKeyframes {
            throw RefinelAnimationParseError("at least \(RefinelAnimationLimits.minKeyframes) keyframes are required")
        }
        if keyframes.count > RefinelAnimationLimits.maxKeyframes {
            throw RefinelAnimationParseError("at most \(RefinelAnimationLimits.maxKeyframes) keyframes are supported")
        }
        let first = keyframes[0]
        let last = keyframes[keyframes.count - 1]
        if abs(first.atPercent - 0.0) > 1e-3 {
            throw RefinelAnimationParseError("the first keyframe must be at 0%")
        }
        if abs(last.atPercent - 100.0) > 1e-3 {
            throw RefinelAnimationParseError("the last keyframe must be at 100%")
        }
        for index in 0..<(keyframes.count - 1) {
            if keyframes[index + 1].atPercent <= keyframes[index].atPercent + 1e-3 {
                throw RefinelAnimationParseError("keyframe times must be strictly increasing")
            }
        }
        for keyframe in keyframes {
            if !keyframe.atPercent.isFinite
                || !keyframe.opacity.isFinite
                || !keyframe.x.isFinite
                || !keyframe.y.isFinite
                || !keyframe.scale.isFinite
                || !keyframe.rotate.isFinite {
                throw RefinelAnimationParseError("keyframe values must be finite numbers")
            }
            if !(0.0...1.0).contains(keyframe.opacity) {
                throw RefinelAnimationParseError("keyframe opacity must be between 0 and 100")
            }
            if !(-RefinelAnimationLimits.maxOffsetPx...RefinelAnimationLimits.maxOffsetPx).contains(keyframe.x)
                || !(-RefinelAnimationLimits.maxOffsetPx...RefinelAnimationLimits.maxOffsetPx).contains(keyframe.y) {
                throw RefinelAnimationParseError("keyframe offsets must be between -500 and 500")
            }
            if !(0.0...RefinelAnimationLimits.maxScale).contains(keyframe.scale) {
                throw RefinelAnimationParseError(
                    "keyframe scale must be between 0 and \(RefinelAnimationLimits.maxScale)"
                )
            }
        }
    }
}
