import SwiftUI
import Foundation

struct RefinelVectorIconShape {
    let filled: Bool
    let draw: (inout Path) -> Void
}

struct RefinelVectorIcon: View {
    let name: String
    let size: CGFloat
    var color: Color = .primary
    let shapes: [RefinelVectorIconShape]

    init(name: String, size: CGFloat, color: Color = .primary, shapes: [RefinelVectorIconShape]) {
        self.name = name
        self.size = size
        self.color = color
        self.shapes = shapes
    }

    init(name: String, size: CGFloat, color: Color = .primary, draw: @escaping (inout Path) -> Void) {
        self.name = name
        self.size = size
        self.color = color
        self.shapes = [RefinelVectorIconShape(filled: false, draw: draw)]
    }

    var body: some View {
        Canvas { context, canvasSize in
            let scale = min(canvasSize.width, canvasSize.height) / 24.0
            let transform = CGAffineTransform(scaleX: scale, y: scale)
            let strokeStyle = StrokeStyle(
                lineWidth: max(1.0, 2.0 * scale),
                lineCap: .round,
                lineJoin: .round
            )
            for shape in shapes {
                var path = Path()
                shape.draw(&path)
                let scaled = path.applying(transform)
                if shape.filled {
                    context.fill(scaled, with: .color(color))
                } else {
                    context.stroke(scaled, with: .color(color), style: strokeStyle)
                }
            }
        }
        .frame(width: size, height: size)
    }
}

public struct RefinelKeyframe: Equatable, Sendable {
    public let atPercent: Double
    public let opacity: Double
    public let x: Double
    public let y: Double
    public let scale: Double
    public let rotation: Double

    public init(
        atPercent: Double,
        opacity: Double,
        x: Double,
        y: Double,
        scale: Double = 1.0,
        rotation: Double = 0.0
    ) {
        self.atPercent = atPercent
        self.opacity = opacity
        self.x = x
        self.y = y
        self.scale = scale
        self.rotation = rotation
    }
}

public struct RefinelCubicBezier: Equatable, Sendable {
    public let x1: Double
    public let y1: Double
    public let x2: Double
    public let y2: Double

    public init(x1: Double, y1: Double, x2: Double, y2: Double) {
        self.x1 = x1
        self.y1 = y1
        self.x2 = x2
        self.y2 = y2
    }

    public func evaluate(_ t: Double) -> Double {
        if !t.isFinite || t <= 0 { return 0 }
        if t >= 1 { return 1 }
        let u = solveU(t)
        let inv = 1 - u
        return 3 * inv * inv * u * y1 + 3 * inv * u * u * y2 + u * u * u
    }

    private func sampleX(_ u: Double) -> Double {
        let inv = 1 - u
        return 3 * inv * inv * u * x1 + 3 * inv * u * u * x2 + u * u * u
    }

    private func sampleDX(_ u: Double) -> Double {
        let inv = 1 - u
        return 3 * inv * inv * x1 + 6 * inv * u * (x2 - x1) + 3 * u * u * (1 - x2)
    }

    private func solveU(_ targetX: Double) -> Double {
        var u = targetX
        for _ in 0..<8 {
            let err = sampleX(u) - targetX
            if abs(err) < 1e-5 { return min(max(u, 0), 1) }
            let dx = sampleDX(u)
            if abs(dx) < 1e-6 { break }
            u -= err / dx
            if !u.isFinite { break }
            u = min(max(u, 0), 1)
        }
        var lo = 0.0
        var hi = 1.0
        for _ in 0..<24 {
            let mid = 0.5 * (lo + hi)
            if sampleX(mid) < targetX { lo = mid } else { hi = mid }
        }
        return 0.5 * (lo + hi)
    }
}

public struct RefinelAnimationFrame: Equatable, Sendable {
    public let opacity: Double
    public let x: Double
    public let y: Double
    public let scale: Double
    public let rotation: Double

    public init(
        opacity: Double,
        x: Double,
        y: Double,
        scale: Double = 1.0,
        rotation: Double = 0.0
    ) {
        self.opacity = opacity
        self.x = x
        self.y = y
        self.scale = scale
        self.rotation = rotation
    }
}

public enum RefinelAnimationLoop: Equatable, Sendable {
    case once
    case infinite
    case alternate
}

public struct RefinelAnimationSpec: Equatable, Sendable {
    public let keyframes: [RefinelKeyframe]
    public let duration: Double
    public let delay: Double
    public let curve: RefinelCubicBezier
    public let loop: RefinelAnimationLoop

    public init(
        keyframes: [RefinelKeyframe],
        duration: Double,
        delay: Double,
        curve: RefinelCubicBezier,
        loop: RefinelAnimationLoop
    ) {
        self.keyframes = keyframes
        self.duration = duration
        self.delay = delay
        self.curve = curve
        self.loop = loop
    }

    public func frame(atProgress progress: Double) -> RefinelAnimationFrame {
        guard let first = keyframes.first, let last = keyframes.last else {
            return RefinelAnimationFrame(opacity: 1, x: 0, y: 0, scale: 1, rotation: 0)
        }
        let percent = min(max(progress, 0), 1) * 100
        if percent <= first.atPercent {
            return RefinelAnimationFrame(
                opacity: min(max(first.opacity, 0), 1),
                x: first.x,
                y: first.y,
                scale: min(max(first.scale, 0), 5),
                rotation: first.rotation
            )
        }
        if percent >= last.atPercent {
            return RefinelAnimationFrame(
                opacity: min(max(last.opacity, 0), 1),
                x: last.x,
                y: last.y,
                scale: min(max(last.scale, 0), 5),
                rotation: last.rotation
            )
        }
        var index = 0
        while index + 1 < keyframes.count && keyframes[index + 1].atPercent < percent {
            index += 1
        }
        let from = keyframes[index]
        let to = keyframes[min(index + 1, keyframes.count - 1)]
        let span = max(to.atPercent - from.atPercent, 1e-6)
        let local = min(max((percent - from.atPercent) / span, 0), 1)
        let eased = curve.evaluate(local)
        return RefinelAnimationFrame(
            opacity: min(max(from.opacity + (to.opacity - from.opacity) * eased, 0), 1),
            x: from.x + (to.x - from.x) * eased,
            y: from.y + (to.y - from.y) * eased,
            scale: min(max(from.scale + (to.scale - from.scale) * eased, 0), 5),
            rotation: from.rotation + (to.rotation - from.rotation) * eased
        )
    }

    public var animation: SwiftUI.Animation {
        let base = SwiftUI.Animation.linear(duration: duration)
        let looping: SwiftUI.Animation
        switch loop {
        case .once:
            looping = base
        case .infinite:
            looping = base.repeatForever(autoreverses: false)
        case .alternate:
            looping = base.repeatForever(autoreverses: true)
        }
        return delay > 0 ? looping.delay(delay) : looping
    }
}

private struct RefinelAnimationDriver: ViewModifier, Animatable {
    let spec: RefinelAnimationSpec
    var progress: Double

    nonisolated var animatableData: Double {
        get { progress }
        set { progress = newValue }
    }

    func body(content: Content) -> some View {
        let frame = spec.frame(atProgress: progress)
        content
            .scaleEffect(frame.scale)
            .rotationEffect(.degrees(frame.rotation))
            .opacity(frame.opacity)
            .offset(x: frame.x, y: frame.y)
    }
}

public struct RefinelAnimationModifier: ViewModifier {
    let keyframes: [RefinelKeyframe]
    let duration: Double
    let delay: Double
    let curve: RefinelCubicBezier
    let loop: RefinelAnimationLoop
    let replayToken: Int
    let playOnAppear: Bool
    @State private var appeared: Bool

    public init(
        keyframes: [RefinelKeyframe],
        duration: Double,
        delay: Double,
        curve: RefinelCubicBezier,
        loop: RefinelAnimationLoop,
        replayToken: Int = 0,
        playOnAppear: Bool = true
    ) {
        self.keyframes = keyframes
        self.duration = duration
        self.delay = delay
        self.curve = curve
        self.loop = loop
        self.replayToken = replayToken
        self.playOnAppear = playOnAppear
        _appeared = State(initialValue: !playOnAppear)
    }

    private var spec: RefinelAnimationSpec {
        RefinelAnimationSpec(
            keyframes: keyframes,
            duration: duration,
            delay: delay,
            curve: curve,
            loop: loop
        )
    }

    public func body(content: Content) -> some View {
        content
            .modifier(RefinelAnimationDriver(spec: spec, progress: appeared ? 1 : 0))
            .animation(spec.animation, value: appeared)
            .onAppear {
                if playOnAppear {
                    appeared = true
                } else if replayToken > 0 {
                    replay()
                }
            }
            .onChange(of: replayToken) { _, _ in replay() }
    }

    private func replay() {
        var transaction = Transaction()
        transaction.disablesAnimations = true
        withTransaction(transaction) {
            appeared = false
        }
        DispatchQueue.main.async {
            withAnimation(spec.animation) {
                appeared = true
            }
        }
    }
}
