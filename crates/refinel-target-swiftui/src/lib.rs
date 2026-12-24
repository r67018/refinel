use refinel_core::ast::{
    ActionDecl, App, BinaryOp, EnumDecl, Expr, FnDecl, FunctionScope, LiteralValue, Pattern,
    PropValue, RecordDecl, Screen, Stmt, TokenCategory, UnaryOp, ValueType, ViewKind, ViewNode,
    is_builtin_pure_fn,
};
use refinel_core::sexpr::format_number;
use refinel_core::{
    AlignAnchor, AxisAlign, CompileError, CompiledBundle, MainAxisJustify, ScrollAxis,
    TargetCompiler, TargetId, TextWrap, VIEWPORT_HEIGHT_VAR, VIEWPORT_WIDTH_VAR,
    capability_supported_on, format_decimal, infer_expr_type, parse_aspect_ratio_str,
    screen_actions_or_ticks_use_viewport, screen_uses_viewport, stmt_contains_async_capability,
    stmt_uses_viewport, verify_app_for_target,
};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;

pub struct SwiftUiCompiler;

impl TargetCompiler for SwiftUiCompiler {
    fn target(&self) -> TargetId {
        TargetId::SwiftUi
    }

    fn compile(&self, app: &App) -> Result<CompiledBundle, CompileError> {
        compile_swiftui(app)
    }
}

pub fn compile_swiftui(app: &App) -> Result<CompiledBundle, CompileError> {
    let report = verify_app_for_target("", app, Some(TargetId::SwiftUi));
    if !report.valid {
        return Err(CompileError::VerificationFailed(report));
    }
    let resolved = app.prepare_for_compile();
    let app = &resolved;

    if app.screens.is_empty() {
        return Err(CompileError::Internal(
            "app must contain at least one screen".to_string(),
        ));
    }

    let mut files = BTreeMap::new();
    let mut permissions = Vec::new();

    // 1. RefinelTokens.swift
    files.insert("RefinelTokens.swift".to_string(), emit_tokens_file(app));

    // 1a. RefinelLayout.swift (parent-relative sizing support)
    files.insert("RefinelLayout.swift".to_string(), emit_layout_file());

    // 1b. RefinelIcons.swift vector fallback for arbitrary Lucide icons
    files.insert("RefinelIcons.swift".to_string(), emit_icons_file());

    // 2. RefinelCapabilities.swift (only when app declares capabilities)
    if !app.capabilities.is_empty() {
        let (cap_source, cap_perms) = emit_capabilities_file(app)?;
        files.insert("RefinelCapabilities.swift".to_string(), cap_source);
        permissions = cap_perms;
    }

    // 3. RefinelLogic.swift (only when app defines records, enums, pure functions, or uses pure logic)
    if app.needs_logic_support() {
        files.insert("RefinelLogic.swift".to_string(), emit_logic_file(app)?);
    }

    // 3b. RefinelAppStore.swift (when app uses shared states, multiple screens, or navigation)
    let use_app_store = app_uses_store(app);
    if use_app_store {
        files.insert(
            "RefinelAppStore.swift".to_string(),
            emit_app_store_file(app)?,
        );
    }

    // 4. <ScreenName>View.swift for every screen
    for screen in &app.screens {
        let view_name = screen_view_name(&screen.name)?;
        let source = emit_screen_file(app, screen, &view_name, use_app_store)?;
        files.insert(format!("{view_name}.swift"), source);
    }

    // 5. <AppName>.swift entry point
    let app_type_name = pascal_case(&app.name);
    if app_type_name.is_empty() {
        return Err(CompileError::Internal(format!(
            "invalid app identifier '{}'",
            app.name
        )));
    }
    let first_screen_view = screen_view_name(&app.screens[0].name)?;
    files.insert(
        format!("{app_type_name}.swift"),
        emit_app_entry_file(app, &app_type_name, &first_screen_view, use_app_store)?,
    );

    Ok(CompiledBundle {
        target: TargetId::SwiftUi.as_str().to_string(),
        files,
        permissions,
    })
}

fn emit_layout_file() -> String {
    r#"import SwiftUI

private struct RefinelParentSizeKey: EnvironmentKey {
    static let defaultValue: CGSize = .zero
}

extension EnvironmentValues {
    var refinelParentSize: CGSize {
        get { self[RefinelParentSizeKey.self] }
        set { self[RefinelParentSizeKey.self] = newValue }
    }
}

private struct RefinelProvideParentSizeModifier: ViewModifier {
    let alignment: Alignment

    func body(content: Content) -> some View {
        GeometryReader { proxy in
            content
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: alignment)
                .environment(\.refinelParentSize, proxy.size)
        }
    }
}

private struct RefinelPercentSizeModifier: ViewModifier {
    let widthPercent: Double?
    let heightPercent: Double?
    let alignment: Alignment

    @Environment(\.refinelParentSize) private var parentSize

    @ViewBuilder
    func body(content: Content) -> some View {
        if widthPercent == nil && heightPercent == nil {
            content
        } else {
            content.frame(
                width: widthPercent.map { parentSize.width * CGFloat($0) / 100.0 },
                height: heightPercent.map { parentSize.height * CGFloat($0) / 100.0 },
                alignment: alignment
            )
        }
    }
}

private struct RefinelSizeConstraintsModifier: ViewModifier {
    let minWidthPercent: Double?
    let maxWidthPercent: Double?
    let minHeightPercent: Double?
    let maxHeightPercent: Double?
    let alignment: Alignment

    @Environment(\.refinelParentSize) private var parentSize

    @ViewBuilder
    func body(content: Content) -> some View {
        if minWidthPercent == nil && maxWidthPercent == nil && minHeightPercent == nil && maxHeightPercent == nil {
            content
        } else {
            content.frame(
                minWidth: minWidthPercent.map { parentSize.width * CGFloat($0) / 100.0 },
                maxWidth: maxWidthPercent.map { parentSize.width * CGFloat($0) / 100.0 },
                minHeight: minHeightPercent.map { parentSize.height * CGFloat($0) / 100.0 },
                maxHeight: maxHeightPercent.map { parentSize.height * CGFloat($0) / 100.0 },
                alignment: alignment
            )
        }
    }
}

extension View {
    func refinelProvideParentSize(alignment: Alignment = .center) -> some View {
        modifier(RefinelProvideParentSizeModifier(alignment: alignment))
    }

    func refinelPercentSize(
        widthPercent: Double?,
        heightPercent: Double?,
        alignment: Alignment = .center
    ) -> some View {
        modifier(
            RefinelPercentSizeModifier(
                widthPercent: widthPercent,
                heightPercent: heightPercent,
                alignment: alignment
            )
        )
    }

    func refinelSizeConstraints(
        minWidthPercent: Double? = nil,
        maxWidthPercent: Double? = nil,
        minHeightPercent: Double? = nil,
        maxHeightPercent: Double? = nil,
        alignment: Alignment = .center
    ) -> some View {
        modifier(
            RefinelSizeConstraintsModifier(
                minWidthPercent: minWidthPercent,
                maxWidthPercent: maxWidthPercent,
                minHeightPercent: minHeightPercent,
                maxHeightPercent: maxHeightPercent,
                alignment: alignment
            )
        )
    }
}

struct RefinelFlowLayout: Layout {
    var spacing: CGFloat = 0

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let maxWidth = proposal.width ?? .infinity
        var lineWidth: CGFloat = 0
        var lineHeight: CGFloat = 0
        var totalWidth: CGFloat = 0
        var totalHeight: CGFloat = 0
        for subview in subviews {
            let size = subview.sizeThatFits(.unspecified)
            let needed = lineWidth == 0 ? size.width : lineWidth + spacing + size.width
            if needed > maxWidth && lineWidth > 0 {
                totalWidth = max(totalWidth, lineWidth)
                totalHeight += lineHeight + spacing
                lineWidth = size.width
                lineHeight = size.height
            } else {
                lineWidth = needed
                lineHeight = max(lineHeight, size.height)
            }
        }
        totalWidth = max(totalWidth, lineWidth)
        totalHeight += lineHeight
        return CGSize(width: totalWidth, height: totalHeight)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var x = bounds.minX
        var y = bounds.minY
        var lineHeight: CGFloat = 0
        for subview in subviews {
            let size = subview.sizeThatFits(.unspecified)
            if x > bounds.minX && x + size.width > bounds.maxX {
                x = bounds.minX
                y += lineHeight + spacing
                lineHeight = 0
            }
            subview.place(at: CGPoint(x: x, y: y), proposal: ProposedViewSize(size))
            x += size.width + spacing
            lineHeight = max(lineHeight, size.height)
        }
    }
}
"#
    .to_string()
}

fn emit_icons_file() -> String {
    let mut out = String::new();
    out.push_str("import SwiftUI\nimport Foundation\n\n");
    out.push_str("struct RefinelVectorIcon: View {\n");
    out.push_str("    let name: String\n");
    out.push_str("    let size: CGFloat\n");
    out.push_str("    let draw: (inout Path) -> Void\n");
    out.push_str("    var body: some View {\n");
    out.push_str("        Canvas { context, canvasSize in\n");
    out.push_str("            let scale = min(canvasSize.width, canvasSize.height) / 24.0\n");
    out.push_str("            var path = Path()\n");
    out.push_str("            draw(&path)\n");
    out.push_str("            let transform = CGAffineTransform(scaleX: scale, y: scale)\n");
    out.push_str("            let scaled = path.applying(transform)\n");
    out.push_str("            context.stroke(scaled, with: .color(.primary), lineWidth: max(1.0, 2.0 * scale))\n");
    out.push_str("        }\n");
    out.push_str("        .frame(width: size, height: size)\n");
    out.push_str("    }\n");
    out.push_str("}\n\n");

    out.push_str(emit_swift_animation_runtime());
    out
}

/// Self-contained SwiftUI animation runtime emitted with generated apps.
///
/// All presets and custom `:keyframes` timelines are compiled to the same
/// keyframe list plus cubic-bezier curve, matching refinel-core timing math:
/// delay holds the 0% frame, per-segment easing, and once/infinite/alternate loops.
fn emit_swift_animation_runtime() -> &'static str {
    r#"public struct RefinelKeyframe: Equatable, Sendable {
    public let atPercent: Double
    public let opacity: Double
    public let x: Double
    public let y: Double

    public init(atPercent: Double, opacity: Double, x: Double, y: Double) {
        self.atPercent = atPercent
        self.opacity = opacity
        self.x = x
        self.y = y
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

    public init(opacity: Double, x: Double, y: Double) {
        self.opacity = opacity
        self.x = x
        self.y = y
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
            return RefinelAnimationFrame(opacity: 1, x: 0, y: 0)
        }
        let percent = min(max(progress, 0), 1) * 100
        if percent <= first.atPercent {
            return RefinelAnimationFrame(
                opacity: min(max(first.opacity, 0), 1),
                x: first.x,
                y: first.y
            )
        }
        if percent >= last.atPercent {
            return RefinelAnimationFrame(
                opacity: min(max(last.opacity, 0), 1),
                x: last.x,
                y: last.y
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
            y: from.y + (to.y - from.y) * eased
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
"#
}

fn emit_logic_file(app: &App) -> Result<String, CompileError> {
    let mut out = String::new();
    out.push_str("import Foundation\n\n");

    // Result type without Swift Error conformance requirement on E
    out.push_str("public enum RefinelResult<T: Equatable, E: Equatable>: Equatable {\n");
    out.push_str("    case ok(T)\n");
    out.push_str("    case err(E)\n\n");
    out.push_str("    public var isOk: Bool {\n");
    out.push_str("        if case .ok = self { return true }\n");
    out.push_str("        return false\n");
    out.push_str("    }\n\n");
    out.push_str("    public var isErr: Bool { !isOk }\n\n");
    out.push_str("    public func unwrapOr(_ defaultValue: T) -> T {\n");
    out.push_str("        switch self {\n");
    out.push_str("        case .ok(let v): return v\n");
    out.push_str("        case .err: return defaultValue\n");
    out.push_str("        }\n");
    out.push_str("    }\n\n");
    out.push_str(
        "    public func mapOk<U: Equatable>(_ transform: (T) -> U) -> RefinelResult<U, E> {\n",
    );
    out.push_str("        switch self {\n");
    out.push_str("        case .ok(let v): return .ok(transform(v))\n");
    out.push_str("        case .err(let e): return .err(e)\n");
    out.push_str("        }\n");
    out.push_str("    }\n\n");
    out.push_str(
        "    public func mapErr<F: Equatable>(_ transform: (E) -> F) -> RefinelResult<T, F> {\n",
    );
    out.push_str("        switch self {\n");
    out.push_str("        case .ok(let v): return .ok(v)\n");
    out.push_str("        case .err(let e): return .err(transform(e))\n");
    out.push_str("        }\n");
    out.push_str("    }\n\n");
    out.push_str("    public func andThen<U: Equatable>(_ transform: (T) -> RefinelResult<U, E>) -> RefinelResult<U, E> {\n");
    out.push_str("        switch self {\n");
    out.push_str("        case .ok(let v): return transform(v)\n");
    out.push_str("        case .err(let e): return .err(e)\n");
    out.push_str("        }\n");
    out.push_str("    }\n");
    out.push_str("}\n\n");

    // Comparable key protocol supporting Int, Double, String, Bool
    out.push_str("public protocol RefinelSortKey {\n");
    out.push_str("    static func refinelLessThan(_ lhs: Self, _ rhs: Self) -> Bool\n");
    out.push_str("}\n");
    out.push_str("extension Int: RefinelSortKey { public static func refinelLessThan(_ lhs: Int, _ rhs: Int) -> Bool { lhs < rhs } }\n");
    out.push_str("extension Double: RefinelSortKey { public static func refinelLessThan(_ lhs: Double, _ rhs: Double) -> Bool { lhs < rhs } }\n");
    out.push_str("extension String: RefinelSortKey { public static func refinelLessThan(_ lhs: String, _ rhs: String) -> Bool { lhs < rhs } }\n");
    out.push_str("extension Bool: RefinelSortKey { public static func refinelLessThan(_ lhs: Bool, _ rhs: Bool) -> Bool { !lhs && rhs } }\n\n");

    // Pure runtime helpers
    out.push_str("public enum RefinelRuntime {\n");
    out.push_str(
        "    public static func parseInt(_ raw: String) -> RefinelResult<Int, String> {\n",
    );
    out.push_str("        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)\n");
    out.push_str("        if let v = Int(trimmed) { return .ok(v) }\n");
    out.push_str("        return .err(\"invalid integer: \\(trimmed)\")\n");
    out.push_str("    }\n\n");
    out.push_str(
        "    public static func parseFloat(_ raw: String) -> RefinelResult<Double, String> {\n",
    );
    out.push_str("        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)\n");
    out.push_str("        if let v = Double(trimmed), v.isFinite { return .ok(v) }\n");
    out.push_str("        return .err(\"invalid float: \\(trimmed)\")\n");
    out.push_str("    }\n\n");
    out.push_str("    public static func strContains(_ s: String, _ sub: String) -> Bool {\n");
    out.push_str("        sub.isEmpty || s.contains(sub)\n");
    out.push_str("    }\n\n");
    out.push_str("    public static func split(_ s: String, _ sep: String) -> [String] {\n");
    out.push_str("        if sep.isEmpty {\n");
    out.push_str("            return [\"\"] + s.map { String($0) } + [\"\"]\n");
    out.push_str("        }\n");
    out.push_str("        return s.components(separatedBy: sep)\n");
    out.push_str("    }\n\n");
    out.push_str("    public static func sortBy<T, K: RefinelSortKey>(_ items: [T], _ keyFn: (T) -> K) -> [T] {\n");
    out.push_str("        let keyed = items.enumerated().map { (idx: $0.offset, item: $0.element, key: keyFn($0.element)) }\n");
    out.push_str("        return keyed.sorted { a, b in\n");
    out.push_str("            if K.refinelLessThan(a.key, b.key) { return true }\n");
    out.push_str("            if K.refinelLessThan(b.key, a.key) { return false }\n");
    out.push_str("            return a.idx < b.idx\n");
    out.push_str("        }.map { $0.item }\n");
    out.push_str("    }\n\n");
    out.push_str("    public static func sortByDesc<T, K: RefinelSortKey>(_ items: [T], _ keyFn: (T) -> K) -> [T] {\n");
    out.push_str("        let keyed = items.enumerated().map { (idx: $0.offset, item: $0.element, key: keyFn($0.element)) }\n");
    out.push_str("        return keyed.sorted { a, b in\n");
    out.push_str("            if K.refinelLessThan(b.key, a.key) { return true }\n");
    out.push_str("            if K.refinelLessThan(a.key, b.key) { return false }\n");
    out.push_str("            return a.idx < b.idx\n");
    out.push_str("        }.map { $0.item }\n");
    out.push_str("    }\n\n");
    out.push_str("    public static func nth<T>(_ items: [T], _ index: Int) -> T? {\n");
    out.push_str("        guard index >= 0 && index < items.count else { return nil }\n");
    out.push_str("        return items[index]\n");
    out.push_str("    }\n\n");
    out.push_str("    public static func append<T>(_ items: [T], _ item: T) -> [T] {\n");
    out.push_str("        var copy = items\n");
    out.push_str("        copy.append(item)\n");
    out.push_str("        return copy\n");
    out.push_str("    }\n\n");
    out.push_str("    public static func take<T>(_ items: [T], _ count: Int) -> [T] {\n");
    out.push_str("        Array(items.prefix(Swift.max(0, count)))\n");
    out.push_str("    }\n\n");
    out.push_str("    public static func drop<T>(_ items: [T], _ count: Int) -> [T] {\n");
    out.push_str("        Array(items.dropFirst(Swift.max(0, count)))\n");
    out.push_str("    }\n\n");
    out.push_str(
        "    public static func clamp<T: Comparable>(_ value: T, _ low: T, _ high: T) -> T {\n",
    );
    out.push_str("        Swift.min(Swift.max(value, low), high)\n");
    out.push_str("    }\n\n");
    out.push_str("    public static func optionUnwrapOr<T>(_ opt: T?, _ defaultValue: T) -> T {\n");
    out.push_str("        opt ?? defaultValue\n");
    out.push_str("    }\n\n");
    out.push_str(
        "    public static func optionMap<T, U>(_ opt: T?, _ transform: (T) -> U) -> U? {\n",
    );
    out.push_str("        opt.map(transform)\n");
    out.push_str("    }\n\n");
    out.push_str(
        "    public static func optionAndThen<T, U>(_ opt: T?, _ transform: (T) -> U?) -> U? {\n",
    );
    out.push_str("        opt.flatMap(transform)\n");
    out.push_str("    }\n\n");
    out.push_str("    public static func keyedItems<T, K: Hashable>(_ xs: [T], _ keyFn: (T) -> K) -> [RefinelKeyedItem<K, T>] {\n");
    out.push_str("        xs.map { RefinelKeyedItem(id: keyFn($0), value: $0) }\n");
    out.push_str("    }\n\n");
    out.push_str(
        "    public static func indexedItems<T>(_ xs: [T]) -> [RefinelKeyedItem<Int, T>] {\n",
    );
    out.push_str(
        "        xs.enumerated().map { RefinelKeyedItem(id: $0.offset, value: $0.element) }\n",
    );
    out.push_str("    }\n");
    out.push_str("}\n\n");
    out.push_str("public struct RefinelKeyedItem<K: Hashable, V>: Identifiable {\n");
    out.push_str("    public let id: K\n");
    out.push_str("    public let value: V\n");
    out.push_str("    public init(id: K, value: V) {\n");
    out.push_str("        self.id = id\n");
    out.push_str("        self.value = value\n");
    out.push_str("    }\n");
    out.push_str("}\n");

    for rec in &app.records {
        out.push('\n');
        emit_record_struct(&mut out, rec);
    }

    for en in &app.enums {
        out.push('\n');
        emit_enum_decl(&mut out, en);
    }

    if !app.functions.is_empty() {
        out.push_str("\npublic enum RefinelLogic {\n");
        let ctx = EmitCtx {
            app,
            screen: None,
            auto_await: false,
            shared_store_prefix: None,
        };
        for f in &app.functions {
            emit_pure_fn(&mut out, f, &ctx, "public static ", 1)?;
            out.push('\n');
        }
        out.push_str("}\n");
    }

    Ok(out)
}

fn emit_record_struct(out: &mut String, rec: &RecordDecl) {
    let type_name = swift_type_ident(&rec.name);
    let _ = writeln!(out, "public struct {type_name}: Equatable {{");
    for f in &rec.fields {
        let fname = swift_ident(&f.name);
        let fty = swift_type(&f.ty);
        let _ = writeln!(out, "    public var {fname}: {fty}");
    }
    let init_params: Vec<String> = rec
        .fields
        .iter()
        .map(|f| format!("{}: {}", swift_ident(&f.name), swift_type(&f.ty)))
        .collect();
    let _ = writeln!(out, "    public init({}) {{", init_params.join(", "));
    for f in &rec.fields {
        let fname = swift_ident(&f.name);
        let _ = writeln!(out, "        self.{fname} = {fname}");
    }
    out.push_str("    }\n");
    out.push_str("}\n");
}

fn emit_enum_decl(out: &mut String, en: &EnumDecl) {
    let type_name = swift_type_ident(&en.name);
    let _ = writeln!(out, "public enum {type_name}: Equatable {{");
    for v in &en.variants {
        let vname = swift_ident(&v.name);
        match &v.payload {
            Some(ty) => {
                let _ = writeln!(out, "    case {vname}({})", swift_type(ty));
            }
            None => {
                let _ = writeln!(out, "    case {vname}");
            }
        }
    }
    out.push_str("}\n");
}

fn emit_pure_fn(
    out: &mut String,
    f: &FnDecl,
    ctx: &EmitCtx<'_>,
    modifiers: &str,
    indent: usize,
) -> Result<(), CompileError> {
    let pad = "    ".repeat(indent);
    let fn_name = swift_ident(&f.name);
    let mut env: HashMap<&str, ValueType> = HashMap::new();
    let mut params_swift = Vec::with_capacity(f.params.len());
    for p in &f.params {
        env.insert(p.name.as_str(), p.ty.clone());
        params_swift.push(format!("_ {}: {}", swift_ident(&p.name), swift_type(&p.ty)));
    }
    let ret = swift_type(&f.ret_ty);
    let _ = writeln!(
        out,
        "{pad}{modifiers}func {fn_name}({}) -> {ret} {{",
        params_swift.join(", ")
    );
    let body_code = emit_expr_coerced(&f.body, &env, Some(&f.ret_ty), ctx)?;
    let _ = writeln!(out, "{pad}    return {body_code}");
    let _ = writeln!(out, "{pad}}}");
    Ok(())
}

fn emit_tokens_file(app: &App) -> String {
    let mut out = String::new();
    out.push_str("import SwiftUI\n");
    out.push_str("#if canImport(UIKit)\n");
    out.push_str("import UIKit\n");
    out.push_str("#elseif canImport(AppKit)\n");
    out.push_str("import AppKit\n");
    out.push_str("#endif\n\n");
    out.push_str("public enum RefinelTokens {\n");
    out.push_str("    public static func dynamicColor(light: String, dark: String) -> Color {\n");
    out.push_str("        #if canImport(UIKit)\n");
    out.push_str("        return Color(UIColor { traits in\n");
    out.push_str("            let hex = traits.userInterfaceStyle == .dark ? dark : light\n");
    out.push_str("            let rgba = parseHexRGBA(hex)\n");
    out.push_str("            return UIColor(red: CGFloat(rgba.r), green: CGFloat(rgba.g), blue: CGFloat(rgba.b), alpha: CGFloat(rgba.a))\n");
    out.push_str("        })\n");
    out.push_str("        #elseif canImport(AppKit)\n");
    out.push_str("        return Color(NSColor(name: nil) { appearance in\n");
    out.push_str(
        "            let isDark = appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua\n",
    );
    out.push_str("            let hex = isDark ? dark : light\n");
    out.push_str("            let rgba = parseHexRGBA(hex)\n");
    out.push_str("            return NSColor(srgbRed: CGFloat(rgba.r), green: CGFloat(rgba.g), blue: CGFloat(rgba.b), alpha: CGFloat(rgba.a))\n");
    out.push_str("        })\n");
    out.push_str("        #else\n");
    out.push_str("        let rgba = parseHexRGBA(light)\n");
    out.push_str(
        "        return Color(.sRGB, red: rgba.r, green: rgba.g, blue: rgba.b, opacity: rgba.a)\n",
    );
    out.push_str("        #endif\n");
    out.push_str("    }\n\n");
    out.push_str("    public static func hexColor(_ hex: String) -> Color {\n");
    out.push_str("        let rgba = parseHexRGBA(hex)\n");
    out.push_str(
        "        return Color(.sRGB, red: rgba.r, green: rgba.g, blue: rgba.b, opacity: rgba.a)\n",
    );
    out.push_str("    }\n\n");
    out.push_str("    private static func parseHexRGBA(_ hex: String) -> (r: Double, g: Double, b: Double, a: Double) {\n");
    out.push_str(
        "        let cleaned = hex.trimmingCharacters(in: CharacterSet(charactersIn: \"#\"))\n",
    );
    out.push_str("        var value: UInt64 = 0\n");
    out.push_str("        Scanner(string: cleaned).scanHexInt64(&value)\n");
    out.push_str("        if cleaned.count == 8 {\n");
    out.push_str("            return (\n");
    out.push_str("                r: Double((value >> 24) & 0xFF) / 255.0,\n");
    out.push_str("                g: Double((value >> 16) & 0xFF) / 255.0,\n");
    out.push_str("                b: Double((value >> 8) & 0xFF) / 255.0,\n");
    out.push_str("                a: Double(value & 0xFF) / 255.0\n");
    out.push_str("            )\n");
    out.push_str("        }\n");
    out.push_str("        return (\n");
    out.push_str("            r: Double((value >> 16) & 0xFF) / 255.0,\n");
    out.push_str("            g: Double((value >> 8) & 0xFF) / 255.0,\n");
    out.push_str("            b: Double(value & 0xFF) / 255.0,\n");
    out.push_str("            a: 1.0\n");
    out.push_str("        )\n");
    out.push_str("    }\n");

    if !app.tokens.colors.is_empty() {
        out.push('\n');
        for color in &app.tokens.colors {
            let ident = token_ident(TokenCategory::Color, &color.name);
            let _ = writeln!(
                out,
                "    public static let {ident}: Color = dynamicColor(light: {}, dark: {})",
                swift_string_literal(&color.light),
                swift_string_literal(&color.dark)
            );
        }
    }

    if !app.tokens.spaces.is_empty() {
        out.push('\n');
        for space in &app.tokens.spaces {
            let ident = token_ident(TokenCategory::Space, &space.name);
            let _ = writeln!(
                out,
                "    public static let {ident}: CGFloat = {}",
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
                "    public static let {ident}: CGFloat = {}",
                format_number(radius.value)
            );
        }
    }

    out.push_str("}\n");
    out
}

fn emit_capabilities_file(app: &App) -> Result<(String, Vec<String>), CompileError> {
    let mut seen = HashSet::new();
    let mut ordered_caps = Vec::new();
    for cap in &app.capabilities {
        if !capability_supported_on(&cap.name, TargetId::SwiftUi) {
            return Err(CompileError::Internal(format!(
                "capability '{}' is not supported on target 'swiftui'",
                cap.name
            )));
        }
        if seen.insert(cap.name.as_str()) {
            ordered_caps.push(cap.name.as_str());
        }
    }

    let needs_ui_appkit = ordered_caps
        .iter()
        .any(|c| matches!(*c, "clipboard/copy" | "haptics/impact"));
    let needs_local_auth = ordered_caps.contains(&"biometrics/authenticate");
    let mut has_http_get = false;
    let mut has_http_post = false;
    let mut has_http_post_json = false;

    let mut permissions = Vec::new();
    let mut out = String::new();

    out.push_str("import Foundation\n");
    if needs_ui_appkit {
        out.push_str("#if canImport(UIKit)\n");
        out.push_str("import UIKit\n");
        out.push_str("#elseif canImport(AppKit)\n");
        out.push_str("import AppKit\n");
        out.push_str("#endif\n");
    }
    if needs_local_auth {
        out.push_str("#if canImport(LocalAuthentication)\n");
        out.push_str("import LocalAuthentication\n");
        out.push_str("#endif\n");
    }

    for cap_name in ordered_caps {
        match cap_name {
            "clipboard/copy" => {
                permissions.push("clipboard/copy".to_string());
                out.push('\n');
                out.push_str("public enum RefinelClipboard {\n");
                out.push_str("    @MainActor\n");
                out.push_str("    public static func copy(_ text: String) async {\n");
                out.push_str("        #if canImport(UIKit)\n");
                out.push_str("        UIPasteboard.general.string = text\n");
                out.push_str("        #elseif canImport(AppKit)\n");
                out.push_str("        let pasteboard = NSPasteboard.general\n");
                out.push_str("        pasteboard.clearContents()\n");
                out.push_str("        pasteboard.setString(text, forType: .string)\n");
                out.push_str("        #endif\n");
                out.push_str("    }\n");
                out.push_str("}\n");
            }
            "haptics/impact" => {
                permissions.push("haptics/impact".to_string());
                out.push('\n');
                out.push_str("public enum RefinelHaptics {\n");
                out.push_str("    @MainActor\n");
                out.push_str("    public static func impact(_ style: String) {\n");
                out.push_str("        #if canImport(UIKit)\n");
                out.push_str(
                    "        let feedbackStyle: UIImpactFeedbackGenerator.FeedbackStyle\n",
                );
                out.push_str("        switch style {\n");
                out.push_str("        case \"light\": feedbackStyle = .light\n");
                out.push_str("        case \"heavy\": feedbackStyle = .heavy\n");
                out.push_str("        case \"soft\": feedbackStyle = .soft\n");
                out.push_str("        case \"rigid\": feedbackStyle = .rigid\n");
                out.push_str("        default: feedbackStyle = .medium\n");
                out.push_str("        }\n");
                out.push_str(
                    "        let generator = UIImpactFeedbackGenerator(style: feedbackStyle)\n",
                );
                out.push_str("        generator.prepare()\n");
                out.push_str("        generator.impactOccurred()\n");
                out.push_str("        #elseif canImport(AppKit)\n");
                out.push_str("        NSHapticFeedbackManager.defaultPerformer.perform(.generic, performanceTime: .default)\n");
                out.push_str("        #endif\n");
                out.push_str("    }\n");
                out.push_str("}\n");
            }
            "biometrics/authenticate" => {
                permissions.push("biometrics/authenticate".to_string());
                out.push('\n');
                out.push_str("public enum RefinelBiometrics {\n");
                out.push_str("    @MainActor\n");
                out.push_str("    @discardableResult\n");
                out.push_str(
                    "    public static func authenticate(_ reason: String) async -> Bool {\n",
                );
                out.push_str("        #if canImport(LocalAuthentication)\n");
                out.push_str("        let context = LAContext()\n");
                out.push_str("        var error: NSError?\n");
                out.push_str("        guard context.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: &error) else {\n");
                out.push_str("            return false\n");
                out.push_str("        }\n");
                out.push_str("        do {\n");
                out.push_str("            return try await context.evaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, localizedReason: reason)\n");
                out.push_str("        } catch {\n");
                out.push_str("            return false\n");
                out.push_str("        }\n");
                out.push_str("        #else\n");
                out.push_str("        return false\n");
                out.push_str("        #endif\n");
                out.push_str("    }\n");
                out.push_str("}\n");
            }
            "http/get" => {
                permissions.push("http/get".to_string());
                has_http_get = true;
            }
            "http/post" => {
                permissions.push("http/post".to_string());
                has_http_post = true;
            }
            "http/post-json" => {
                permissions.push("http/post-json".to_string());
                has_http_post_json = true;
            }
            other => {
                return Err(CompileError::Internal(format!(
                    "unsupported capability '{other}' on target 'swiftui'"
                )));
            }
        }
    }

    if has_http_get || has_http_post || has_http_post_json {
        out.push('\n');
        out.push_str("public enum RefinelHttp {\n");
        out.push_str("    private static func parseURL(_ text: String) -> URL? {\n");
        out.push_str("        guard let url = URL(string: text),\n");
        out.push_str("              let scheme = url.scheme?.lowercased(),\n");
        out.push_str("              scheme == \"http\" || scheme == \"https\",\n");
        out.push_str("              let host = url.host,\n");
        out.push_str("              !host.isEmpty else {\n");
        out.push_str("            return nil\n");
        out.push_str("        }\n");
        out.push_str("        return url\n");
        out.push_str("    }\n\n");
        out.push_str("    private static func applyHeaders(_ headers: [HttpHeader], to request: inout URLRequest) {\n");
        out.push_str("        for header in headers {\n");
        out.push_str(
            "            request.setValue(header.value, forHTTPHeaderField: header.name)\n",
        );
        out.push_str("        }\n");
        out.push_str("    }\n\n");
        out.push_str(
            "    private static func send(_ request: URLRequest) async -> RefinelResult<HttpResponse, HttpError> {\n",
        );
        out.push_str("        do {\n");
        out.push_str(
            "            let (data, response) = try await URLSession.shared.data(for: request)\n",
        );
        out.push_str("            guard let http = response as? HTTPURLResponse else {\n");
        out.push_str(
            "                return .err(.requestFailed(\"HTTP response was unavailable\"))\n",
        );
        out.push_str("            }\n");
        out.push_str("            var headers: [HttpHeader] = []\n");
        out.push_str("            for (name, value) in http.allHeaderFields {\n");
        out.push_str("                headers.append(HttpHeader(name: String(describing: name), value: String(describing: value)))\n");
        out.push_str("            }\n");
        out.push_str("            return .ok(HttpResponse(status: http.statusCode, headers: headers, body: String(decoding: data, as: UTF8.self)))\n");
        out.push_str("        } catch {\n");
        out.push_str("            return .err(.requestFailed(error.localizedDescription))\n");
        out.push_str("        }\n");
        out.push_str("    }\n");
        if has_http_get {
            out.push('\n');
            out.push_str("    public static func get(_ urlText: String, headers: [HttpHeader] = []) async -> RefinelResult<HttpResponse, HttpError> {\n");
            out.push_str("        guard let url = parseURL(urlText) else {\n");
            out.push_str("            return .err(.invalidUrl)\n");
            out.push_str("        }\n");
            out.push_str("        var request = URLRequest(url: url)\n");
            out.push_str("        request.httpMethod = \"GET\"\n");
            out.push_str("        applyHeaders(headers, to: &request)\n");
            out.push_str("        return await send(request)\n");
            out.push_str("    }\n");
        }
        if has_http_post {
            out.push('\n');
            out.push_str("    public static func post(_ urlText: String, _ body: String, headers: [HttpHeader] = []) async -> RefinelResult<HttpResponse, HttpError> {\n");
            out.push_str("        guard let url = parseURL(urlText) else {\n");
            out.push_str("            return .err(.invalidUrl)\n");
            out.push_str("        }\n");
            out.push_str("        var request = URLRequest(url: url)\n");
            out.push_str("        request.httpMethod = \"POST\"\n");
            out.push_str("        request.setValue(\"text/plain; charset=utf-8\", forHTTPHeaderField: \"Content-Type\")\n");
            out.push_str("        applyHeaders(headers, to: &request)\n");
            out.push_str("        request.httpBody = Data(body.utf8)\n");
            out.push_str("        return await send(request)\n");
            out.push_str("    }\n");
        }
        if has_http_post_json {
            out.push('\n');
            out.push_str("    public static func postJson(_ urlText: String, _ body: String, headers: [HttpHeader] = []) async -> RefinelResult<HttpResponse, HttpError> {\n");
            out.push_str("        guard let url = parseURL(urlText) else {\n");
            out.push_str("            return .err(.invalidUrl)\n");
            out.push_str("        }\n");
            out.push_str("        var request = URLRequest(url: url)\n");
            out.push_str("        request.httpMethod = \"POST\"\n");
            out.push_str("        request.setValue(\"application/json\", forHTTPHeaderField: \"Content-Type\")\n");
            out.push_str("        applyHeaders(headers, to: &request)\n");
            out.push_str("        request.httpBody = Data(body.utf8)\n");
            out.push_str("        return await send(request)\n");
            out.push_str("    }\n");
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

fn swift_action_call_target(app: &App, screen: Option<&Screen>, name: &str) -> String {
    let method = swift_ident(name);
    match app.resolve_action(screen, name) {
        Some((refinel_core::ast::ActionScope::App, _)) => format!("refinelStore.{method}"),
        _ => method,
    }
}

fn route_case_name(screen_name: &str) -> String {
    swift_ident(screen_name)
}

fn emit_app_store_file(app: &App) -> Result<String, CompileError> {
    let pure_ctx = EmitCtx {
        app,
        screen: None,
        auto_await: false,
        shared_store_prefix: None,
    };
    let mut out = String::new();
    out.push_str("import SwiftUI\nimport Combine\n\n");

    out.push_str("public enum RefinelRoute {\n");
    for screen in &app.screens {
        let case_name = route_case_name(&screen.name);
        if screen.params.is_empty() {
            let _ = writeln!(out, "    case {case_name}");
        } else {
            let fields: Vec<String> = screen
                .params
                .iter()
                .map(|p| format!("{}: {}", swift_ident(&p.name), swift_type(&p.ty)))
                .collect();
            let _ = writeln!(out, "    case {case_name}({})", fields.join(", "));
        }
    }
    out.push_str("}\n\n");

    out.push_str("public struct RefinelStackEntry: Identifiable {\n");
    out.push_str("    public let id: UUID\n");
    out.push_str("    public let route: RefinelRoute\n\n");
    out.push_str("    public init(route: RefinelRoute) {\n");
    out.push_str("        self.id = UUID()\n");
    out.push_str("        self.route = route\n");
    out.push_str("    }\n");
    out.push_str("}\n\n");

    let initial_case = route_case_name(&app.screens[0].name);
    out.push_str("@MainActor\n");
    out.push_str("public final class RefinelAppStore: ObservableObject {\n");
    out.push_str("    @Published public var routeStack: [RefinelStackEntry]\n");
    for st in &app.states {
        let ident = swift_ident(&st.name);
        let ty = swift_type(&st.ty);
        let _ = writeln!(out, "    @Published public var {ident}: {ty}");
    }
    out.push_str("\n    public init() {\n");
    let _ = writeln!(
        out,
        "        self.routeStack = [RefinelStackEntry(route: .{initial_case})]"
    );
    for st in &app.states {
        let ident = swift_ident(&st.name);
        let init_code = emit_expr_coerced(&st.init, &HashMap::new(), Some(&st.ty), &pure_ctx)?;
        let _ = writeln!(out, "        self.{ident} = {init_code}");
    }
    out.push_str("    }\n\n");
    out.push_str("    public var canGoBack: Bool {\n");
    out.push_str("        routeStack.count > 1\n");
    out.push_str("    }\n\n");
    out.push_str("    public func navigate(_ route: RefinelRoute) {\n");
    out.push_str("        routeStack.append(RefinelStackEntry(route: route))\n");
    out.push_str("    }\n\n");
    out.push_str("    public func replace(_ route: RefinelRoute) {\n");
    out.push_str("        let entry = RefinelStackEntry(route: route)\n");
    out.push_str("        if routeStack.isEmpty {\n");
    out.push_str("            routeStack = [entry]\n");
    out.push_str("        } else {\n");
    out.push_str("            routeStack[routeStack.count - 1] = entry\n");
    out.push_str("        }\n");
    out.push_str("    }\n\n");
    out.push_str("    public func back() {\n");
    out.push_str("        if routeStack.count > 1 {\n");
    out.push_str("            routeStack.removeLast()\n");
    out.push_str("        }\n");
    out.push_str("    }\n");
    if !app.actions.is_empty() {
        let state_types: HashMap<&str, ValueType> = app
            .states
            .iter()
            .map(|st| (st.name.as_str(), st.ty.clone()))
            .collect();
        let action_ctx = EmitCtx {
            app,
            screen: None,
            auto_await: true,
            shared_store_prefix: None,
        };
        for action in &app.actions {
            out.push('\n');
            emit_action_method_with_visibility(
                &mut out,
                action,
                &state_types,
                &action_ctx,
                "public",
            )?;
        }
    }
    out.push_str("}\n");

    Ok(out)
}

fn emit_app_entry_file(
    app: &App,
    app_type_name: &str,
    first_screen_view: &str,
    use_app_store: bool,
) -> Result<String, CompileError> {
    if !use_app_store {
        return Ok(format!(
            "import SwiftUI\n\n@main\nstruct {app_type_name}: App {{\n    var body: some Scene {{\n        WindowGroup {{\n            {first_screen_view}()\n        }}\n    }}\n}}\n"
        ));
    }

    let mut out = String::new();
    out.push_str("import SwiftUI\n\n");
    out.push_str("public struct RefinelRootView: View {\n");
    out.push_str("    @StateObject private var store = RefinelAppStore()\n\n");
    out.push_str("    public init() {}\n\n");
    out.push_str("    public var body: some View {\n");
    out.push_str("        ZStack {\n");
    out.push_str("            ForEach(Array(store.routeStack.enumerated()), id: \\.element.id) { index, entry in\n");
    out.push_str("                let isTop = index == store.routeStack.count - 1\n");
    out.push_str("                routeView(for: entry.route)\n");
    out.push_str("                    .opacity(isTop ? 1 : 0)\n");
    out.push_str("                    .allowsHitTesting(isTop)\n");
    out.push_str("                    .accessibilityHidden(!isTop)\n");
    out.push_str("            }\n");
    out.push_str("        }\n");
    out.push_str("    }\n\n");
    out.push_str("    @ViewBuilder\n");
    out.push_str("    private func routeView(for route: RefinelRoute) -> some View {\n");
    out.push_str("        switch route {\n");
    for screen in &app.screens {
        let case_name = route_case_name(&screen.name);
        let view_name = screen_view_name(&screen.name)?;
        if screen.params.is_empty() {
            let _ = writeln!(out, "        case .{case_name}:");
            let _ = writeln!(out, "            {view_name}(store: store)");
        } else {
            let bindings: Vec<String> = screen
                .params
                .iter()
                .map(|p| format!("let {}", swift_ident(&p.name)))
                .collect();
            let args: Vec<String> = screen
                .params
                .iter()
                .map(|p| {
                    let ident = swift_ident(&p.name);
                    format!("{ident}: {ident}")
                })
                .collect();
            let _ = writeln!(out, "        case .{case_name}({}):", bindings.join(", "));
            let _ = writeln!(
                out,
                "            {view_name}(store: store, {})",
                args.join(", ")
            );
        }
    }
    out.push_str("        }\n");
    out.push_str("    }\n");
    out.push_str("}\n\n");
    out.push_str("@main\n");
    let _ = writeln!(out, "struct {app_type_name}: App {{");
    out.push_str("    var body: some Scene {\n");
    out.push_str("        WindowGroup {\n");
    out.push_str("            RefinelRootView()\n");
    out.push_str("        }\n");
    out.push_str("    }\n");
    out.push_str("}\n");
    Ok(out)
}

#[derive(Clone, Copy)]
struct EmitCtx<'a> {
    app: &'a App,
    screen: Option<&'a Screen>,
    auto_await: bool,
    shared_store_prefix: Option<&'static str>,
}

fn emit_screen_file(
    app: &App,
    screen: &Screen,
    view_name: &str,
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
    let mut actions_map: HashMap<&str, &ActionDecl> = app
        .actions
        .iter()
        .map(|a| (a.name.as_str(), a))
        .collect();
    for a in &screen.actions {
        actions_map.insert(a.name.as_str(), a);
    }
    let pure_ctx = EmitCtx {
        app,
        screen: Some(screen),
        auto_await: false,
        shared_store_prefix: None,
    };

    let mut out = String::new();
    out.push_str("import SwiftUI\n\n");
    let _ = writeln!(out, "public struct {view_name}: View {{");
    let uses_animation_triggers = screen.actions.iter().any(|a| a.body.contains_animate())
        || refinel_core::view_has_animation_trigger(&screen.view);
    let uses_viewport = screen_uses_viewport(screen);
    let actions_use_viewport = screen_actions_or_ticks_use_viewport(screen);

    if use_app_store {
        out.push_str("    @ObservedObject private var refinelStore: RefinelAppStore\n");
    }

    for param in &screen.params {
        let ident = swift_ident(&param.name);
        let ty = swift_type(&param.ty);
        let _ = writeln!(out, "    private let {ident}: {ty}");
    }

    if use_app_store {
        for st in &screen.states {
            let ident = swift_ident(&st.name);
            let ty = swift_type(&st.ty);
            let _ = writeln!(out, "    @State private var {ident}: {ty}");
        }
    } else {
        for st in &screen.states {
            let ident = swift_ident(&st.name);
            let ty = swift_type(&st.ty);
            let init_code = emit_expr_coerced(&st.init, &HashMap::new(), Some(&st.ty), &pure_ctx)?;
            let _ = writeln!(out, "    @State private var {ident}: {ty} = {init_code}");
        }
    }

    if uses_animation_triggers {
        out.push_str("    @State private var __refinelMotionReplay: [String: Int] = [:]\n");
    }
    if actions_use_viewport {
        out.push_str("    @State private var refinelViewportWidthState: Double = 1280\n");
        out.push_str("    @State private var refinelViewportHeightState: Double = 800\n");
    }

    if use_app_store && !app.states.is_empty() {
        out.push('\n');
        for st in &app.states {
            let ident = swift_ident(&st.name);
            let ty = swift_type(&st.ty);
            let _ = writeln!(out, "    private var {ident}: {ty} {{");
            let _ = writeln!(out, "        get {{ refinelStore.{ident} }}");
            let _ = writeln!(out, "        nonmutating set {{ refinelStore.{ident} = newValue }}");
            out.push_str("    }\n");
        }
    }

    if use_app_store || !screen.states.is_empty() || uses_animation_triggers {
        out.push('\n');
    }

    if use_app_store {
        let mut init_params = vec!["store: RefinelAppStore".to_string()];
        for param in &screen.params {
            init_params.push(format!(
                "{}: {}",
                swift_ident(&param.name),
                swift_type(&param.ty)
            ));
        }
        let _ = writeln!(out, "    public init({}) {{", init_params.join(", "));
        out.push_str("        self._refinelStore = ObservedObject(wrappedValue: store)\n");
        for param in &screen.params {
            let ident = swift_ident(&param.name);
            let _ = writeln!(out, "        self.{ident} = {ident}");
        }
        let mut init_env: HashMap<&str, ValueType> = HashMap::new();
        for st in &app.states {
            init_env.insert(st.name.as_str(), st.ty.clone());
        }
        for param in &screen.params {
            init_env.insert(param.name.as_str(), param.ty.clone());
        }
        let init_ctx = EmitCtx {
            app,
            screen: Some(screen),
            auto_await: false,
            shared_store_prefix: Some("store."),
        };
        for st in &screen.states {
            let ident = swift_ident(&st.name);
            let init_code = emit_expr_coerced(&st.init, &init_env, Some(&st.ty), &init_ctx)?;
            let _ = writeln!(out, "        self._{ident} = State(initialValue: {init_code})");
        }
        out.push_str("    }\n\n");
    } else {
        out.push_str("    public init() {}\n\n");
    }

    out.push_str("    public var body: some View {\n");
    let mut loop_counter = 0usize;
    if uses_viewport {
        out.push_str("        GeometryReader { refinelViewportProxy in\n");
        out.push_str("            let refinelViewportWidth = Double(refinelViewportProxy.size.width)\n");
        out.push_str("            let refinelViewportHeight = Double(refinelViewportProxy.size.height)\n");
        out.push_str("            let _ = (refinelViewportWidth, refinelViewportHeight)\n");
        emit_view_node(
            &mut out,
            &pure_ctx,
            &screen.view,
            &state_types,
            &actions_map,
            3,
            true,
            &mut loop_counter,
            &[],
        )?;
        if actions_use_viewport {
            out.push_str("            .onAppear {\n");
            out.push_str("                refinelViewportWidthState = Double(refinelViewportProxy.size.width)\n");
            out.push_str("                refinelViewportHeightState = Double(refinelViewportProxy.size.height)\n");
            out.push_str("            }\n");
            out.push_str("            .onChange(of: refinelViewportProxy.size) { _, newSize in\n");
            out.push_str("                refinelViewportWidthState = Double(newSize.width)\n");
            out.push_str("                refinelViewportHeightState = Double(newSize.height)\n");
            out.push_str("            }\n");
        }
        out.push_str("        }\n");
    } else {
        emit_view_node(
            &mut out,
            &pure_ctx,
            &screen.view,
            &state_types,
            &actions_map,
            2,
            true,
            &mut loop_counter,
            &[],
        )?;
    }
    out.push_str("    }\n");

    for f in &screen.functions {
        out.push('\n');
        emit_pure_fn(&mut out, f, &pure_ctx, "private static ", 1)?;
    }

    let action_ctx = EmitCtx {
        app,
        screen: Some(screen),
        auto_await: true,
        shared_store_prefix: None,
    };
    for action in &screen.actions {
        out.push('\n');
        emit_action_method(&mut out, action, &state_types, &action_ctx)?;
    }

    out.push_str("}\n");
    Ok(out)
}

fn emit_action_method(
    out: &mut String,
    action: &ActionDecl,
    state_types: &HashMap<&str, ValueType>,
    ctx: &EmitCtx<'_>,
) -> Result<(), CompileError> {
    emit_action_method_with_visibility(out, action, state_types, ctx, "private")
}

fn emit_action_method_with_visibility(
    out: &mut String,
    action: &ActionDecl,
    state_types: &HashMap<&str, ValueType>,
    ctx: &EmitCtx<'_>,
    visibility: &str,
) -> Result<(), CompileError> {
    let is_async = action.is_async() || stmt_contains_async_capability(&action.body);
    let method_name = swift_ident(&action.name);

    let mut env = state_types.clone();
    let mut params_swift = Vec::with_capacity(action.params.len());
    for param in &action.params {
        let p_ident = swift_ident(&param.name);
        let p_ty = param.ty.clone().unwrap_or(ValueType::String);
        env.insert(param.name.as_str(), p_ty.clone());
        params_swift.push(format!("_ {p_ident}: {}", swift_type(&p_ty)));
    }

    if is_async {
        out.push_str("    @MainActor\n");
        let _ = writeln!(
            out,
            "    {visibility} func {method_name}({}) async {{",
            params_swift.join(", ")
        );
    } else {
        let _ = writeln!(
            out,
            "    {visibility} func {method_name}({}) {{",
            params_swift.join(", ")
        );
    }

    if stmt_uses_viewport(&action.body) {
        out.push_str("        let refinelViewportWidth = refinelViewportWidthState\n");
        out.push_str("        let refinelViewportHeight = refinelViewportHeightState\n");
        out.push_str("        let _ = (refinelViewportWidth, refinelViewportHeight)\n");
    }
    emit_stmt(out, &action.body, state_types, &env, ctx, 2)?;
    out.push_str("    }\n");
    Ok(())
}

fn emit_stmt(
    out: &mut String,
    stmt: &Stmt,
    state_types: &HashMap<&str, ValueType>,
    env: &HashMap<&str, ValueType>,
    ctx: &EmitCtx<'_>,
    indent: usize,
) -> Result<(), CompileError> {
    let pad = "    ".repeat(indent);
    match stmt {
        Stmt::Do { stmts, .. } => {
            for s in stmts {
                emit_stmt(out, s, state_types, env, ctx, indent)?;
            }
            Ok(())
        }
        Stmt::Set { target, value, .. } => {
            let target_ident = swift_ident(target);
            let expected = state_types.get(target.as_str());
            let val_code = emit_expr_coerced(value, env, expected, ctx)?;
            let _ = writeln!(out, "{pad}{target_ident} = {val_code}");
            Ok(())
        }
        Stmt::Await { expr, .. } => {
            let no_auto = EmitCtx {
                auto_await: false,
                ..*ctx
            };
            let code = emit_expr(expr, env, None, true, &no_auto)?;
            let is_sync_cap = matches!(
                expr,
                Expr::CallCapability { capability, .. } if !capability_is_async(capability)
            );
            if is_sync_cap {
                let _ = writeln!(out, "{pad}{code}");
            } else {
                let _ = writeln!(out, "{pad}await {code}");
            }
            Ok(())
        }
        Stmt::Animate { node_id, .. } => {
            let _ = writeln!(
                out,
                "{pad}__refinelMotionReplay[{}, default: 0] += 1",
                swift_string_literal(node_id)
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
            let case_name = route_case_name(screen);
            let route_expr = if args.is_empty() {
                format!(".{case_name}")
            } else {
                let mut rendered_args = Vec::with_capacity(args.len());
                for (param, arg) in target_screen.params.iter().zip(args.iter()) {
                    let arg_code = emit_expr_coerced(arg, env, Some(&param.ty), ctx)?;
                    rendered_args.push(format!("{}: {arg_code}", swift_ident(&param.name)));
                }
                format!(".{case_name}({})", rendered_args.join(", "))
            };
            let store_receiver = if ctx.screen.is_some() {
                "refinelStore"
            } else {
                "self"
            };
            let _ = writeln!(out, "{pad}{store_receiver}.{method}({route_expr})");
            let _ = writeln!(out, "{pad}return");
            Ok(())
        }
        Stmt::Back { .. } => {
            let store_receiver = if ctx.screen.is_some() {
                "refinelStore"
            } else {
                "self"
            };
            let _ = writeln!(out, "{pad}{store_receiver}.back()");
            let _ = writeln!(out, "{pad}return");
            Ok(())
        }
        Stmt::If {
            cond,
            then_branch,
            else_branch,
            ..
        } => {
            let cond_code = emit_expr(cond, env, Some(&ValueType::Bool), true, ctx)?;
            let _ = writeln!(out, "{pad}if {cond_code} {{");
            emit_stmt(out, then_branch, state_types, env, ctx, indent + 1)?;
            if let Some(eb) = else_branch {
                let _ = writeln!(out, "{pad}}} else {{");
                emit_stmt(out, eb, state_types, env, ctx, indent + 1)?;
            }
            let _ = writeln!(out, "{pad}}}");
            Ok(())
        }
        Stmt::Let { bindings, body, .. } => {
            let mut local_env = env.clone();
            let _ = writeln!(out, "{pad}do {{");
            for b in bindings {
                let b_ident = swift_ident(&b.name);
                let inferred = infer_expr_type(ctx.app, ctx.screen, &b.value, &local_env, None);
                let val_code = emit_expr(&b.value, &local_env, inferred.as_ref(), true, ctx)?;
                let _ = writeln!(out, "{pad}    let {b_ident} = {val_code}");
                if let Some(ty) = inferred {
                    local_env.insert(b.name.as_str(), ty);
                }
            }
            emit_stmt(out, body, state_types, &local_env, ctx, indent + 1)?;
            let _ = writeln!(out, "{pad}}}");
            Ok(())
        }
        Stmt::Match {
            scrutinee, arms, ..
        } => {
            let scrut_ty = infer_expr_type(ctx.app, ctx.screen, scrutinee, env, None);
            let scrut_code = emit_expr(scrutinee, env, scrut_ty.as_ref(), true, ctx)?;
            let _ = writeln!(out, "{pad}switch {scrut_code} {{");
            for arm in arms {
                let mut arm_env = env.clone();
                let case_pat =
                    emit_swift_pattern(&arm.pattern, scrut_ty.as_ref(), &mut arm_env, ctx.app);
                let _ = writeln!(out, "{pad}{case_pat}");
                emit_stmt(out, &arm.body, state_types, &arm_env, ctx, indent + 1)?;
            }
            let _ = writeln!(out, "{pad}}}");
            Ok(())
        }
        Stmt::Expr(expr) => match expr {
            Expr::CallCapability { capability, .. } => {
                let no_auto = EmitCtx {
                    auto_await: false,
                    ..*ctx
                };
                let code = emit_expr(expr, env, None, true, &no_auto)?;
                if capability_is_async(capability) {
                    let _ = writeln!(out, "{pad}await {code}");
                } else {
                    let _ = writeln!(out, "{pad}{code}");
                }
                Ok(())
            }
            _ => {
                let code = emit_expr(expr, env, None, true, ctx)?;
                let _ = writeln!(out, "{pad}_ = {code}");
                Ok(())
            }
        },
    }
}

fn swift_animation_modifier(node: &ViewNode, replay_animations: bool) -> String {
    let Some(spec) = refinel_core::AnimationSpec::from_view_node(node) else {
        return String::new();
    };
    let keyframes = spec
        .timeline()
        .iter()
        .map(|kf| {
            format!(
                "RefinelKeyframe(atPercent: {}, opacity: {}, x: {}, y: {})",
                format_decimal(kf.at_percent, 3),
                format_decimal(kf.opacity, 4),
                format_decimal(kf.x, 3),
                format_decimal(kf.y, 3),
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    let curve = spec.easing_curve();
    let loop_keyword = match spec.loop_mode {
        refinel_core::AnimationLoop::Once => ".once",
        refinel_core::AnimationLoop::Infinite => ".infinite",
        refinel_core::AnimationLoop::Alternate => ".alternate",
    };
    let mut replay_arg = if replay_animations {
        format!(
            ", replayToken: __refinelMotionReplay[{}, default: 0]",
            swift_string_literal(node.id.as_deref().unwrap_or(""))
        )
    } else {
        String::new()
    };
    if replay_animations && node.animate_on().is_some() {
        replay_arg.push_str(", playOnAppear: false");
    }
    format!(
        ".modifier(RefinelAnimationModifier(keyframes: [{keyframes}], duration: {}, delay: {}, curve: RefinelCubicBezier(x1: {}, y1: {}, x2: {}, y2: {}), loop: {loop_keyword}{replay_arg}))",
        format_decimal(spec.duration_ms / 1000.0, 4),
        format_decimal(spec.delay_ms / 1000.0, 4),
        format_decimal(curve.x1, 4),
        format_decimal(curve.y1, 4),
        format_decimal(curve.x2, 4),
        format_decimal(curve.y2, 4),
    )
}

fn view_has_percent_size(node: &ViewNode) -> bool {
    node.prop("width").and_then(|p| p.percent()).is_some()
        || node.prop("height").and_then(|p| p.percent()).is_some()
        || node.prop("min-width").and_then(|p| p.percent()).is_some()
        || node.prop("max-width").and_then(|p| p.percent()).is_some()
        || node.prop("min-height").and_then(|p| p.percent()).is_some()
        || node.prop("max-height").and_then(|p| p.percent()).is_some()
        || node.children.iter().any(view_has_percent_size)
}

fn container_needs_parent_size(node: &ViewNode) -> bool {
    node.children.iter().any(view_has_percent_size)
}

#[allow(clippy::too_many_arguments)]
fn emit_view_node(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    actions: &HashMap<&str, &ActionDecl>,
    indent: usize,
    is_root: bool,
    loop_counter: &mut usize,
    loop_entries: &[String],
) -> Result<(), CompileError> {
    if let Some(vis_prop) = node.prop("visible") {
        match &vis_prop.value {
            PropValue::Literal(LiteralValue::Bool(false)) => {
                let pad = "    ".repeat(indent);
                let _ = writeln!(out, "{pad}EmptyView()");
                return Ok(());
            }
            PropValue::Expr { expr, .. } => {
                let pad = "    ".repeat(indent);
                let cond_code = emit_expr(expr, env, Some(&ValueType::Bool), true, ctx)?;
                let _ = writeln!(out, "{pad}if {cond_code} {{");
                emit_view_node_inner(
                    out,
                    ctx,
                    node,
                    env,
                    actions,
                    indent + 1,
                    is_root,
                    loop_counter,
                    loop_entries,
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
        actions,
        indent,
        is_root,
        loop_counter,
        loop_entries,
    )
}

#[allow(clippy::too_many_arguments)]
fn emit_view_node_inner(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    actions: &HashMap<&str, &ActionDecl>,
    indent: usize,
    is_root: bool,
    loop_counter: &mut usize,
    loop_entries: &[String],
) -> Result<(), CompileError> {
    let app = ctx.app;
    let pad = "    ".repeat(indent);
    let node_id = node.id.as_deref().unwrap_or("");
    let view_id_expr = emit_swift_view_id(node_id, loop_entries);
    let replay_animations = ctx.screen.is_some_and(|screen| {
        screen.actions.iter().any(|a| a.body.contains_animate())
            || refinel_core::view_has_animation_trigger(&screen.view)
    });
    let anim_suffix = swift_animation_modifier(node, replay_animations);
    let emit_anim = |out: &mut String, pad: &str| {
        if !anim_suffix.is_empty() {
            let _ = writeln!(out, "{pad}{anim_suffix}");
        }
    };

    let effective_kind = match (node.kind, prop_keyword(node, "direction")) {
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
    };

    match effective_kind {
        ViewKind::VStack => {
            let anchor = AlignAnchor::from_keyword_for_kind(
                ViewKind::VStack,
                prop_keyword(node, "align"),
            );
            let align = swift_horizontal_alignment(anchor.horizontal);
            let justify = prop_keyword(node, "justify").and_then(MainAxisJustify::from_keyword);
            let scroll = ScrollAxis::from_node(node);
            let spacing = match node.prop("gap") {
                Some(p) => emit_dimension_prop(ctx, &p.value, env)?,
                None => "0".to_string(),
            };
            let stack_indent = if scroll != ScrollAxis::None {
                let axes = swift_scroll_axes(scroll);
                let _ = writeln!(out, "{pad}ScrollView({axes}) {{");
                indent + 1
            } else {
                indent
            };
            let stack_pad = "    ".repeat(stack_indent);
            let _ = writeln!(
                out,
                "{stack_pad}VStack(alignment: {align}, spacing: {spacing}) {{"
            );
            emit_swift_stack_children(
                out,
                ctx,
                &node.children,
                justify,
                env,
                actions,
                stack_indent + 1,
                loop_counter,
                loop_entries,
            )?;
            let _ = writeln!(out, "{stack_pad}}}");
            if scroll != ScrollAxis::None {
                let _ = writeln!(out, "{pad}}}");
            }
            emit_container_modifiers(out, ctx, node, env, actions, node_id, &pad, is_root)?;
            let _ = writeln!(out, "{pad}.id({view_id_expr})");
            emit_anim(out, &pad);
        }
        ViewKind::HStack => {
            let anchor = AlignAnchor::from_keyword_for_kind(
                ViewKind::HStack,
                prop_keyword(node, "align"),
            );
            let align = swift_vertical_alignment(anchor.vertical);
            let justify = prop_keyword(node, "justify").and_then(MainAxisJustify::from_keyword);
            let scroll = ScrollAxis::from_node(node);
            let wrap = swift_container_wrap(node);
            let spacing = match node.prop("gap") {
                Some(p) => emit_dimension_prop(ctx, &p.value, env)?,
                None => "0".to_string(),
            };
            let stack_indent = if scroll != ScrollAxis::None {
                let axes = swift_scroll_axes(scroll);
                let _ = writeln!(out, "{pad}ScrollView({axes}) {{");
                indent + 1
            } else {
                indent
            };
            let stack_pad = "    ".repeat(stack_indent);
            if wrap {
                let _ = writeln!(out, "{stack_pad}RefinelFlowLayout(spacing: {spacing}) {{");
            } else {
                let _ = writeln!(
                    out,
                    "{stack_pad}HStack(alignment: {align}, spacing: {spacing}) {{"
                );
            }
            emit_swift_stack_children(
                out,
                ctx,
                &node.children,
                if wrap { None } else { justify },
                env,
                actions,
                stack_indent + 1,
                loop_counter,
                loop_entries,
            )?;
            let _ = writeln!(out, "{stack_pad}}}");
            if scroll != ScrollAxis::None {
                let _ = writeln!(out, "{pad}}}");
            }
            emit_container_modifiers(out, ctx, node, env, actions, node_id, &pad, is_root)?;
            let _ = writeln!(out, "{pad}.id({view_id_expr})");
            emit_anim(out, &pad);
        }
        ViewKind::Box | ViewKind::ZStack => {
            let align = swift_alignment(AlignAnchor::from_keyword_for_kind(
                node.kind,
                prop_keyword(node, "align"),
            ));
            let scroll = ScrollAxis::from_node(node);
            let stack_indent = if scroll != ScrollAxis::None {
                let axes = swift_scroll_axes(scroll);
                let _ = writeln!(out, "{pad}ScrollView({axes}) {{");
                indent + 1
            } else {
                indent
            };
            let stack_pad = "    ".repeat(stack_indent);
            let _ = writeln!(out, "{stack_pad}ZStack(alignment: {align}) {{");
            if node.children.is_empty() {
                let _ = writeln!(out, "{stack_pad}    EmptyView()");
            } else {
                for child in &node.children {
                    emit_view_node(
                        out,
                        ctx,
                        child,
                        env,
                        actions,
                        stack_indent + 1,
                        false,
                        loop_counter,
                        loop_entries,
                    )?;
                }
            }
            let _ = writeln!(out, "{stack_pad}}}");
            if scroll != ScrollAxis::None {
                let _ = writeln!(out, "{pad}}}");
            }
            emit_container_modifiers(out, ctx, node, env, actions, node_id, &pad, is_root)?;
            let _ = writeln!(out, "{pad}.id({view_id_expr})");
            emit_anim(out, &pad);
        }
        ViewKind::Grid => {
            let anchor = AlignAnchor::from_keyword_for_kind(
                ViewKind::Grid,
                prop_keyword(node, "align"),
            );
            let align = swift_alignment(anchor);
            let h_align = swift_horizontal_alignment(anchor.horizontal);
            let base_gap = match node.prop("gap") {
                Some(g) => emit_dimension_prop(ctx, &g.value, env)?,
                None => "0".to_string(),
            };
            let col_gap = match node.prop("column-gap") {
                Some(g) => emit_dimension_prop(ctx, &g.value, env)?,
                None => base_gap.clone(),
            };
            let row_gap = match node.prop("row-gap") {
                Some(g) => emit_dimension_prop(ctx, &g.value, env)?,
                None => base_gap,
            };
            let cols_expr = match node.prop("columns") {
                Some(c) => match &c.value {
                    PropValue::Literal(LiteralValue::Int(i)) => (*i).max(1).to_string(),
                    PropValue::Expr { expr, .. } => {
                        let code = emit_expr_coerced(expr, env, Some(&ValueType::Int), ctx)?;
                        format!("Swift.max(1, {code})")
                    }
                    _ => "2".to_string(),
                },
                None => "2".to_string(),
            };
            let scroll = ScrollAxis::from_node(node);
            let stack_indent = if scroll != ScrollAxis::None {
                let axes = swift_scroll_axes(scroll);
                let _ = writeln!(out, "{pad}ScrollView({axes}) {{");
                indent + 1
            } else {
                indent
            };
            let stack_pad = "    ".repeat(stack_indent);
            let _ = writeln!(
                out,
                "{stack_pad}LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: {col_gap}, alignment: {align}), count: {cols_expr}), alignment: {h_align}, spacing: {row_gap}) {{"
            );
            if node.children.is_empty() {
                let _ = writeln!(out, "{stack_pad}    EmptyView()");
            } else {
                for child in &node.children {
                    emit_view_node(
                        out,
                        ctx,
                        child,
                        env,
                        actions,
                        stack_indent + 1,
                        false,
                        loop_counter,
                        loop_entries,
                    )?;
                }
            }
            let _ = writeln!(out, "{stack_pad}}}");
            if scroll != ScrollAxis::None {
                let _ = writeln!(out, "{pad}}}");
            }
            emit_container_modifiers(out, ctx, node, env, actions, node_id, &pad, is_root)?;
            let _ = writeln!(out, "{pad}.id({view_id_expr})");
            emit_anim(out, &pad);
        }
        ViewKind::Text => {
            let val_prop = node
                .prop("value")
                .ok_or_else(|| CompileError::Internal("text node missing :value".to_string()))?;
            let text_expr = emit_string_prop(ctx, &val_prop.value, env)?;
            let size = match node.prop("size") {
                Some(p) => emit_dimension_prop(ctx, &p.value, env)?,
                None => "16".to_string(),
            };
            let font_expr = emit_font_expr(node, &size, "regular");
            let fg = match node.prop("color") {
                Some(p) => emit_color_prop(app, &p.value)?,
                None => ".primary".to_string(),
            };

            if let Some(icon_name) = prop_icon(node) {
                let icon_expr = swift_icon_expr(icon_name, &size);
                match &val_prop.value {
                    PropValue::Literal(LiteralValue::Str(s)) if s.is_empty() => {
                        let _ = writeln!(out, "{pad}{icon_expr}");
                    }
                    PropValue::Literal(_) => {
                        let _ = writeln!(out, "{pad}HStack(spacing: 6) {{");
                        let _ = writeln!(out, "{pad}    {icon_expr}");
                        let _ = writeln!(out, "{pad}    Text({text_expr})");
                        let _ = writeln!(out, "{pad}}}");
                    }
                    _ => {
                        let _ = writeln!(out, "{pad}HStack(spacing: 6) {{");
                        let _ = writeln!(out, "{pad}    let __refinelText = {text_expr}");
                        let _ = writeln!(out, "{pad}    {icon_expr}");
                        let _ = writeln!(out, "{pad}    if !__refinelText.isEmpty {{");
                        let _ = writeln!(out, "{pad}        Text(__refinelText)");
                        let _ = writeln!(out, "{pad}    }}");
                        let _ = writeln!(out, "{pad}}}");
                    }
                }
            } else {
                let _ = writeln!(out, "{pad}Text({text_expr})");
            }
            let _ = writeln!(out, "{pad}    .font({font_expr})");
            let _ = writeln!(out, "{pad}    .foregroundStyle({fg})");

            if let Some(align_kw) = prop_keyword(node, "align") {
                let text_align = match align_kw {
                    "leading" | "left" => ".leading",
                    "trailing" | "right" => ".trailing",
                    _ => ".center",
                };
                let _ = writeln!(out, "{pad}    .multilineTextAlignment({text_align})");
            }
            match TextWrap::from_node(node) {
                TextWrap::Wrap => {}
                TextWrap::NoWrap => {
                    let _ = writeln!(out, "{pad}    .lineLimit(1)");
                    let _ = writeln!(out, "{pad}    .fixedSize(horizontal: true, vertical: false)");
                }
                TextWrap::Ellipsis => {
                    let _ = writeln!(out, "{pad}    .lineLimit(1)");
                    let _ = writeln!(out, "{pad}    .truncationMode(.tail)");
                }
            }
            emit_swift_padding_modifiers(out, ctx, node, env, &format!("{pad}    "), None)?;
            emit_frame_modifier(out, ctx, node, env, &format!("{pad}    "), is_root)?;
            if let Some(bg) = node.prop("bg") {
                let bg_val = emit_color_prop(app, &bg.value)?;
                let _ = writeln!(out, "{pad}    .background({bg_val})");
            }
            let rad_val = match node.prop("radius") {
                Some(rad) => emit_dimension_prop(ctx, &rad.value, env)?,
                None => "0".to_string(),
            };
            if node.prop("radius").is_some() {
                let _ = writeln!(
                    out,
                    "{pad}    .clipShape(RoundedRectangle(cornerRadius: {rad_val}, style: .continuous))"
                );
            }
            emit_shadow_modifier(out, ctx, node, env, &format!("{pad}    "))?;
            emit_border_overlay(out, ctx, node, env, &format!("{pad}    "), &rad_val)?;
            emit_swift_margin_modifiers(out, ctx, node, env, &format!("{pad}    "))?;
            let _ = writeln!(out, "{pad}    .id({view_id_expr})");
            emit_anim(out, &format!("{pad}    "));
        }
        ViewKind::Button => {
            let has_children = !node.children.is_empty();
            let label_prop = node.prop("label");
            let label_expr = match label_prop {
                Some(lp) => emit_string_prop(ctx, &lp.value, env)?,
                None if has_children => "\"\"".to_string(),
                None => {
                    return Err(CompileError::Internal(
                        "button node missing :label".to_string(),
                    ));
                }
            };
            let size = match node.prop("size") {
                Some(p) => emit_dimension_prop(ctx, &p.value, env)?,
                None => "16".to_string(),
            };
            let font_expr = emit_font_expr(node, &size, "medium");
            let fg = match node.prop("color") {
                Some(p) => emit_color_prop(app, &p.value)?,
                None => ".primary".to_string(),
            };

            let tap_targets = ctx
                .screen
                .map(|screen| {
                    refinel_core::collect_animation_trigger_targets(&screen.view, "tap", node_id)
                })
                .unwrap_or_default();
            let tap_action = node.prop("on-tap").and_then(|tap| match &tap.value {
                PropValue::ActionCall { name, args } => Some((name.as_str(), args.as_slice())),
                _ => None,
            });
            if tap_action.is_some() || !tap_targets.is_empty() {
                let _ = writeln!(out, "{pad}Button(action: {{");
                if let Some((name, args)) = tap_action {
                    let action_decl = actions.get(name).copied();
                    let is_async = action_decl
                        .is_some_and(|a| a.is_async() || stmt_contains_async_capability(&a.body));
                    let method = swift_action_call_target(app, ctx.screen, name);
                    let mut call_args = Vec::with_capacity(args.len());
                    for (idx, arg) in args.iter().enumerate() {
                        let expected = action_decl
                            .and_then(|a| a.params.get(idx))
                            .and_then(|p| p.ty.as_ref());
                        call_args.push(emit_expr_coerced(arg, env, expected, ctx)?);
                    }
                    let call = format!("{method}({})", call_args.join(", "));
                    if is_async {
                        let task_ctor = if swift_shadows_concurrency_task(app) {
                            "_Concurrency.Task"
                        } else {
                            "Task"
                        };
                        let _ = writeln!(out, "{pad}    {task_ctor} {{");
                        let _ = writeln!(out, "{pad}        await {call}");
                        let _ = writeln!(out, "{pad}    }}");
                    } else {
                        let _ = writeln!(out, "{pad}    {call}");
                    }
                }
                for target in &tap_targets {
                    let _ = writeln!(
                        out,
                        "{pad}    __refinelMotionReplay[{}, default: 0] += 1",
                        swift_string_literal(target)
                    );
                }
                let _ = writeln!(out, "{pad}}}) {{");
            } else {
                let _ = writeln!(out, "{pad}Button(action: {{}}) {{");
            }

            let inner_pad = format!("{pad}    ");
            let mod_pad = format!("{pad}        ");
            if has_children {
                let _ = writeln!(out, "{inner_pad}HStack(spacing: 0) {{");
                for child in &node.children {
                    emit_view_node(
                        out,
                        ctx,
                        child,
                        env,
                        actions,
                        indent + 2,
                        false,
                        loop_counter,
                        loop_entries,
                    )?;
                }
                let _ = writeln!(out, "{inner_pad}}}");
            } else if let Some(icon_name) = prop_icon(node) {
                let icon_expr = swift_icon_expr(icon_name, &size);
                match label_prop.map(|p| &p.value) {
                    Some(PropValue::Literal(LiteralValue::Str(s))) if s.is_empty() => {
                        let _ = writeln!(out, "{inner_pad}{icon_expr}");
                    }
                    Some(PropValue::Literal(_)) => {
                        let _ = writeln!(out, "{inner_pad}HStack(spacing: 6) {{");
                        let _ = writeln!(out, "{mod_pad}{icon_expr}");
                        let _ = writeln!(out, "{mod_pad}Text({label_expr})");
                        let _ = writeln!(out, "{inner_pad}}}");
                    }
                    _ => {
                        let _ = writeln!(out, "{inner_pad}HStack(spacing: 6) {{");
                        let _ = writeln!(out, "{mod_pad}let __refinelLabel = {label_expr}");
                        let _ = writeln!(out, "{mod_pad}{icon_expr}");
                        let _ = writeln!(out, "{mod_pad}if !__refinelLabel.isEmpty {{");
                        let _ = writeln!(out, "{mod_pad}    Text(__refinelLabel)");
                        let _ = writeln!(out, "{mod_pad}}}");
                        let _ = writeln!(out, "{inner_pad}}}");
                    }
                }
            } else {
                let _ = writeln!(out, "{inner_pad}Text({label_expr})");
            }
            if !has_children {
                let _ = writeln!(out, "{mod_pad}.font({font_expr})");
                let _ = writeln!(out, "{mod_pad}.foregroundStyle({fg})");
            }
            let is_icon_only = !has_children
                && prop_icon(node).is_some()
                && matches!(label_prop.map(|p| &p.value), Some(PropValue::Literal(LiteralValue::Str(s))) if s.is_empty());
            let has_explicit_size =
                !is_root && (node.prop("width").is_some() || node.prop("height").is_some());
            let default_btn_pad = if has_children || (is_icon_only && has_explicit_size) {
                None
            } else if is_icon_only {
                Some("10")
            } else {
                Some("EdgeInsets(top: 10, leading: 16, bottom: 10, trailing: 16)")
            };
            emit_swift_padding_modifiers(out, ctx, node, env, &mod_pad, default_btn_pad)?;
            emit_frame_modifier(out, ctx, node, env, &mod_pad, is_root)?;
            if let Some(bg) = node.prop("bg") {
                let bg_val = emit_color_prop(app, &bg.value)?;
                let _ = writeln!(out, "{mod_pad}.background({bg_val})");
            }
            let rad_val = match node.prop("radius") {
                Some(r) => emit_dimension_prop(ctx, &r.value, env)?,
                None => "0".to_string(),
            };
            let _ = writeln!(
                out,
                "{mod_pad}.clipShape(RoundedRectangle(cornerRadius: {rad_val}, style: .continuous))"
            );
            emit_shadow_modifier(out, ctx, node, env, &mod_pad)?;
            emit_border_overlay(out, ctx, node, env, &mod_pad, &rad_val)?;
            emit_swift_margin_modifiers(out, ctx, node, env, &mod_pad)?;
            let _ = writeln!(out, "{pad}}}");
            let _ = writeln!(out, "{pad}.buttonStyle(.plain)");
            let _ = writeln!(out, "{pad}.id({view_id_expr})");
            emit_anim(out, &pad);
        }
        ViewKind::TextField => {
            let placeholder_expr = match node.prop("placeholder") {
                Some(p) => emit_string_prop(ctx, &p.value, env)?,
                None => "\"\"".to_string(),
            };
            let bind_prop = node.prop("bind").ok_or_else(|| {
                CompileError::Internal("text-field node missing :bind".to_string())
            })?;
            let binding_expr = match &bind_prop.value {
                PropValue::StateBind { name } => {
                    let ident = swift_ident(name);
                    if app.find_state(name).is_some() {
                        format!("$refinelStore.{ident}")
                    } else {
                        format!("${ident}")
                    }
                }
                _ => {
                    return Err(CompileError::Internal(
                        "text-field :bind must be a state binding".to_string(),
                    ));
                }
            };
            let size = match node.prop("size") {
                Some(p) => emit_dimension_prop(ctx, &p.value, env)?,
                None => "16".to_string(),
            };
            let font_expr = emit_font_expr(node, &size, "regular");
            let fg = match node.prop("color") {
                Some(p) => emit_color_prop(app, &p.value)?,
                None => ".primary".to_string(),
            };

            let _ = writeln!(
                out,
                "{pad}TextField({placeholder_expr}, text: {binding_expr})"
            );
            let _ = writeln!(out, "{pad}    .textFieldStyle(.plain)");
            let _ = writeln!(out, "{pad}    .font({font_expr})");
            let _ = writeln!(out, "{pad}    .foregroundStyle({fg})");

            if let Some(align_kw) = prop_keyword(node, "align") {
                let text_align = match align_kw {
                    "leading" | "left" => ".leading",
                    "trailing" | "right" => ".trailing",
                    _ => ".center",
                };
                let _ = writeln!(out, "{pad}    .multilineTextAlignment({text_align})");
            }
            if let Some(p) = node.prop("padding") {
                let p_val = emit_dimension_prop(ctx, &p.value, env)?;
                let _ = writeln!(out, "{pad}    .padding({p_val})");
            } else {
                let _ = writeln!(
                    out,
                    "{pad}    .padding(EdgeInsets(top: 10, leading: 12, bottom: 10, trailing: 12))"
                );
            }
            emit_frame_modifier(out, ctx, node, env, &format!("{pad}    "), is_root)?;
            if let Some(bg) = node.prop("bg") {
                let bg_val = emit_color_prop(app, &bg.value)?;
                let _ = writeln!(out, "{pad}    .background({bg_val})");
            }
            let rad_val = match node.prop("radius") {
                Some(r) => emit_dimension_prop(ctx, &r.value, env)?,
                None => "0".to_string(),
            };
            let _ = writeln!(
                out,
                "{pad}    .clipShape(RoundedRectangle(cornerRadius: {rad_val}, style: .continuous))"
            );
            emit_shadow_modifier(out, ctx, node, env, &format!("{pad}    "))?;
            emit_border_overlay(out, ctx, node, env, &format!("{pad}    "), &rad_val)?;
            if let Some(m) = node.prop("margin") {
                let m_val = emit_dimension_prop(ctx, &m.value, env)?;
                let _ = writeln!(out, "{pad}    .padding({m_val})");
            }
            let submit_targets = ctx
                .screen
                .map(|screen| {
                    refinel_core::collect_animation_trigger_targets(
                        &screen.view,
                        "submit",
                        node_id,
                    )
                })
                .unwrap_or_default();
            let submit_action = node.prop("on-submit").and_then(|submit| match &submit.value {
                PropValue::ActionCall { name, args } => Some((name.as_str(), args.as_slice())),
                _ => None,
            });
            if submit_action.is_some() || !submit_targets.is_empty() {
                let _ = writeln!(out, "{pad}    .onSubmit {{");
                if let Some((name, args)) = submit_action {
                    let action_decl = actions.get(name).copied();
                    let is_async = action_decl
                        .is_some_and(|a| a.is_async() || stmt_contains_async_capability(&a.body));
                    let method = swift_action_call_target(app, ctx.screen, name);
                    let mut call_args = Vec::with_capacity(args.len());
                    for (idx, arg) in args.iter().enumerate() {
                        let expected = action_decl
                            .and_then(|a| a.params.get(idx))
                            .and_then(|p| p.ty.as_ref());
                        call_args.push(emit_expr_coerced(arg, env, expected, ctx)?);
                    }
                    let call = format!("{method}({})", call_args.join(", "));
                    if is_async {
                        let task_ctor = if swift_shadows_concurrency_task(app) {
                            "_Concurrency.Task"
                        } else {
                            "Task"
                        };
                        let _ = writeln!(out, "{pad}        {task_ctor} {{");
                        let _ = writeln!(out, "{pad}            await {call}");
                        let _ = writeln!(out, "{pad}        }}");
                    } else {
                        let _ = writeln!(out, "{pad}        {call}");
                    }
                }
                for target in &submit_targets {
                    let _ = writeln!(
                        out,
                        "{pad}        __refinelMotionReplay[{}, default: 0] += 1",
                        swift_string_literal(target)
                    );
                }
                let _ = writeln!(out, "{pad}    }}");
            }
            let _ = writeln!(out, "{pad}    .id({view_id_expr})");
            emit_anim(out, &format!("{pad}    "));
        }
        ViewKind::TextArea => {
            let placeholder_expr = match node.prop("placeholder") {
                Some(p) => emit_string_prop(ctx, &p.value, env)?,
                None => "\"\"".to_string(),
            };
            let bind_prop = node.prop("bind").ok_or_else(|| {
                CompileError::Internal("text-area node missing :bind".to_string())
            })?;
            let (state_ident, binding_expr) = match &bind_prop.value {
                PropValue::StateBind { name } => {
                    let ident = swift_ident(name);
                    let binding = if app.find_state(name).is_some() {
                        format!("$refinelStore.{ident}")
                    } else {
                        format!("${ident}")
                    };
                    (ident, binding)
                }
                _ => {
                    return Err(CompileError::Internal(
                        "text-area :bind must be a state binding".to_string(),
                    ));
                }
            };
            let rows = match node.prop("rows").map(|p| &p.value) {
                Some(PropValue::Literal(LiteralValue::Int(i))) => *i,
                _ => 4,
            };
            let size = match node.prop("size") {
                Some(p) => emit_dimension_prop(ctx, &p.value, env)?,
                None => "15".to_string(),
            };
            let font_expr = emit_font_expr(node, &size, "regular");
            let fg = match node.prop("color") {
                Some(p) => emit_color_prop(app, &p.value)?,
                None => ".primary".to_string(),
            };
            let rad_val = match node.prop("radius") {
                Some(r) => emit_dimension_prop(ctx, &r.value, env)?,
                None => "8".to_string(),
            };
            let min_h = rows.max(1) * 22 + 16;
            let _ = writeln!(out, "{pad}ZStack(alignment: .topLeading) {{");
            let _ = writeln!(out, "{pad}    TextEditor(text: {binding_expr})");
            let _ = writeln!(out, "{pad}        .scrollContentBackground(.hidden)");
            let _ = writeln!(out, "{pad}        .font({font_expr})");
            let _ = writeln!(out, "{pad}        .foregroundStyle({fg})");
            let _ = writeln!(out, "{pad}        .frame(minHeight: {min_h})");
            let _ = writeln!(out, "{pad}    if {state_ident}.isEmpty {{");
            let _ = writeln!(out, "{pad}        Text({placeholder_expr})");
            let _ = writeln!(out, "{pad}            .font({font_expr})");
            let _ = writeln!(out, "{pad}            .foregroundStyle({fg}.opacity(0.45))");
            let _ = writeln!(out, "{pad}            .padding(.top, 8)");
            let _ = writeln!(out, "{pad}            .padding(.leading, 5)");
            let _ = writeln!(out, "{pad}            .allowsHitTesting(false)");
            let _ = writeln!(out, "{pad}    }}");
            let _ = writeln!(out, "{pad}}}");
            let _ = writeln!(out, "{pad}    .padding(8)");
            emit_frame_modifier(out, ctx, node, env, &format!("{pad}    "), is_root)?;
            if let Some(bg) = node.prop("bg") {
                let bg_val = emit_color_prop(app, &bg.value)?;
                let _ = writeln!(out, "{pad}    .background({bg_val})");
            }
            let _ = writeln!(
                out,
                "{pad}    .clipShape(RoundedRectangle(cornerRadius: {rad_val}, style: .continuous))"
            );
            emit_shadow_modifier(out, ctx, node, env, &format!("{pad}    "))?;
            emit_border_overlay(out, ctx, node, env, &format!("{pad}    "), &rad_val)?;
            let _ = writeln!(out, "{pad}    .id({view_id_expr})");
            emit_anim(out, &format!("{pad}    "));
        }
        ViewKind::PasswordField => {
            let placeholder_expr = match node.prop("placeholder") {
                Some(p) => emit_string_prop(ctx, &p.value, env)?,
                None => "\"\"".to_string(),
            };
            let bind_prop = node.prop("bind").ok_or_else(|| {
                CompileError::Internal("password-field node missing :bind".to_string())
            })?;
            let binding_expr = match &bind_prop.value {
                PropValue::StateBind { name } => {
                    let ident = swift_ident(name);
                    if app.find_state(name).is_some() {
                        format!("$refinelStore.{ident}")
                    } else {
                        format!("${ident}")
                    }
                }
                _ => {
                    return Err(CompileError::Internal(
                        "password-field :bind must be a state binding".to_string(),
                    ));
                }
            };
            let size = match node.prop("size") {
                Some(p) => emit_dimension_prop(ctx, &p.value, env)?,
                None => "16".to_string(),
            };
            let font_expr = emit_font_expr(node, &size, "regular");
            let fg = match node.prop("color") {
                Some(p) => emit_color_prop(app, &p.value)?,
                None => ".primary".to_string(),
            };
            let rad_val = match node.prop("radius") {
                Some(r) => emit_dimension_prop(ctx, &r.value, env)?,
                None => "8".to_string(),
            };
            let _ = writeln!(
                out,
                "{pad}SecureField({placeholder_expr}, text: {binding_expr})"
            );
            let _ = writeln!(out, "{pad}    .textFieldStyle(.plain)");
            let _ = writeln!(out, "{pad}    .font({font_expr})");
            let _ = writeln!(out, "{pad}    .foregroundStyle({fg})");
            let _ = writeln!(
                out,
                "{pad}    .padding(EdgeInsets(top: 10, leading: 12, bottom: 10, trailing: 12))"
            );
            emit_frame_modifier(out, ctx, node, env, &format!("{pad}    "), is_root)?;
            if let Some(bg) = node.prop("bg") {
                let bg_val = emit_color_prop(app, &bg.value)?;
                let _ = writeln!(out, "{pad}    .background({bg_val})");
            }
            let _ = writeln!(
                out,
                "{pad}    .clipShape(RoundedRectangle(cornerRadius: {rad_val}, style: .continuous))"
            );
            emit_shadow_modifier(out, ctx, node, env, &format!("{pad}    "))?;
            emit_border_overlay(out, ctx, node, env, &format!("{pad}    "), &rad_val)?;
            let _ = writeln!(out, "{pad}    .id({view_id_expr})");
            emit_anim(out, &format!("{pad}    "));
        }
        ViewKind::Image => {
            let src_val = match node.prop("src").map(|p| &p.value) {
                Some(PropValue::AssetRef { name, .. }) => app
                    .find_asset(name)
                    .map(|a| a.path.clone())
                    .unwrap_or_else(|| name.clone()),
                Some(PropValue::Literal(LiteralValue::Str(s))) => s.clone(),
                _ => String::new(),
            };
            let fit_mod = match prop_keyword(node, "fit") {
                Some("contain") => ".scaledToFit()",
                Some("fill") => "",
                _ => ".scaledToFill()",
            };
            let rad_val = match node.prop("radius") {
                Some(r) => emit_dimension_prop(ctx, &r.value, env)?,
                None => "0".to_string(),
            };
            let aspect_expr = emit_aspect_ratio_expr(ctx, node, env)?;
            if let Some(ratio) = &aspect_expr {
                let _ = writeln!(out, "{pad}Color.clear");
                let _ = writeln!(out, "{pad}    .aspectRatio({ratio}, contentMode: .fit)");
                let _ = writeln!(out, "{pad}    .overlay(");
                if src_val.starts_with("http://") || src_val.starts_with("https://") {
                    let _ = writeln!(
                        out,
                        "{pad}        AsyncImage(url: URL(string: {})) {{ phase in",
                        swift_string_literal(&src_val)
                    );
                    let _ = writeln!(out, "{pad}            if let image = phase.image {{");
                    let _ = writeln!(out, "{pad}                image.resizable(){fit_mod}");
                    let _ = writeln!(
                        out,
                        "{pad}            }} else {{ Color.secondary.opacity(0.12) }}"
                    );
                    let _ = writeln!(out, "{pad}        }}");
                } else {
                    let asset_name = std::path::Path::new(&src_val)
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or(&src_val);
                    let _ = writeln!(out, "{pad}        Image({})", swift_string_literal(asset_name));
                    let _ = writeln!(out, "{pad}            .resizable()");
                    if !fit_mod.is_empty() {
                        let _ = writeln!(out, "{pad}            {fit_mod}");
                    }
                }
                let _ = writeln!(out, "{pad}    )");
            } else if src_val.starts_with("http://") || src_val.starts_with("https://") {
                let _ = writeln!(
                    out,
                    "{pad}AsyncImage(url: URL(string: {})) {{ phase in",
                    swift_string_literal(&src_val)
                );
                let _ = writeln!(out, "{pad}    if let image = phase.image {{");
                let _ = writeln!(out, "{pad}        image.resizable(){fit_mod}");
                let _ = writeln!(out, "{pad}    }} else {{ Color.secondary.opacity(0.12) }}");
                let _ = writeln!(out, "{pad}}}");
            } else {
                let asset_name = std::path::Path::new(&src_val)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or(&src_val);
                let _ = writeln!(
                    out,
                    "{pad}Image({})",
                    swift_string_literal(asset_name)
                );
                let _ = writeln!(out, "{pad}    .resizable()");
                if !fit_mod.is_empty() {
                    let _ = writeln!(out, "{pad}    {fit_mod}");
                }
            }
            emit_frame_modifier_inner(
                out,
                ctx,
                node,
                env,
                &format!("{pad}    "),
                is_root,
                aspect_expr.is_some(),
            )?;
            let _ = writeln!(out, "{pad}    .clipped()");
            let _ = writeln!(
                out,
                "{pad}    .clipShape(RoundedRectangle(cornerRadius: {rad_val}, style: .continuous))"
            );
            emit_shadow_modifier(out, ctx, node, env, &format!("{pad}    "))?;
            let _ = writeln!(out, "{pad}    .id({view_id_expr})");
            emit_anim(out, &format!("{pad}    "));
        }
        ViewKind::Toggle => {
            let label_expr = match node.prop("label") {
                Some(p) => emit_string_prop(ctx, &p.value, env)?,
                None => "\"\"".to_string(),
            };
            let bind_prop = node.prop("bind").ok_or_else(|| {
                CompileError::Internal("toggle node missing :bind".to_string())
            })?;
            let (state_ident, binding_expr) = match &bind_prop.value {
                PropValue::StateBind { name } => {
                    let ident = swift_ident(name);
                    let binding = if app.find_state(name).is_some() {
                        format!("$refinelStore.{ident}")
                    } else {
                        format!("${ident}")
                    };
                    (ident, binding)
                }
                _ => return Err(CompileError::Internal("toggle :bind must be a state binding".to_string())),
            };
            let _ = writeln!(out, "{pad}Toggle({label_expr}, isOn: {binding_expr})");
            if let Some(accent) = node.prop("accent") {
                let accent_val = emit_color_prop(app, &accent.value)?;
                let _ = writeln!(out, "{pad}    .tint({accent_val})");
            }
            if let Some(change) = node.prop("on-change")
                && let PropValue::ActionCall { name, args } = &change.value
            {
                let method = swift_action_call_target(app, ctx.screen, name);
                let mut call_args = Vec::with_capacity(args.len());
                for arg in args {
                    call_args.push(emit_expr(arg, env, None, true, ctx)?);
                }
                let _ = writeln!(
                    out,
                    "{pad}    .onChange(of: {state_ident}) {{ _, _ in {method}({}) }}",
                    call_args.join(", ")
                );
            }
            emit_frame_modifier(out, ctx, node, env, &format!("{pad}    "), is_root)?;
            let _ = writeln!(out, "{pad}    .id({view_id_expr})");
            emit_anim(out, &format!("{pad}    "));
        }
        ViewKind::Checkbox => {
            let label_expr = match node.prop("label") {
                Some(p) => emit_string_prop(ctx, &p.value, env)?,
                None => "\"\"".to_string(),
            };
            let bind_prop = node.prop("bind").ok_or_else(|| {
                CompileError::Internal("checkbox node missing :bind".to_string())
            })?;
            let state_ident = match &bind_prop.value {
                PropValue::StateBind { name } => swift_ident(name),
                _ => return Err(CompileError::Internal("checkbox :bind must be a state binding".to_string())),
            };
            let accent = match node.prop("accent") {
                Some(p) => emit_color_prop(app, &p.value)?,
                None => "Color.accentColor".to_string(),
            };
            let fg = match node.prop("color") {
                Some(p) => emit_color_prop(app, &p.value)?,
                None => ".primary".to_string(),
            };
            let _ = writeln!(out, "{pad}Button(action: {{");
            let _ = writeln!(out, "{pad}    {state_ident}.toggle()");
            if let Some(change) = node.prop("on-change")
                && let PropValue::ActionCall { name, args } = &change.value
            {
                let method = swift_action_call_target(app, ctx.screen, name);
                let mut call_args = Vec::with_capacity(args.len());
                for arg in args {
                    call_args.push(emit_expr(arg, env, None, true, ctx)?);
                }
                let _ = writeln!(out, "{pad}    {method}({})", call_args.join(", "));
            }
            let _ = writeln!(out, "{pad}}}) {{");
            let _ = writeln!(out, "{pad}    HStack(spacing: 8) {{");
            let _ = writeln!(
                out,
                "{pad}        Image(systemName: {state_ident} ? \"checkmark.square.fill\" : \"square\")"
            );
            let _ = writeln!(
                out,
                "{pad}            .foregroundStyle({state_ident} ? {accent} : Color.secondary)"
            );
            let _ = writeln!(out, "{pad}        Text({label_expr}).foregroundStyle({fg})");
            let _ = writeln!(out, "{pad}    }}");
            let _ = writeln!(out, "{pad}}}");
            let _ = writeln!(out, "{pad}    .buttonStyle(.plain)");
            let _ = writeln!(out, "{pad}    .id({view_id_expr})");
            emit_anim(out, &format!("{pad}    "));
        }
        ViewKind::Slider => {
            let bind_prop = node.prop("bind").ok_or_else(|| {
                CompileError::Internal("slider node missing :bind".to_string())
            })?;
            let (raw_state_name, state_ident) = match &bind_prop.value {
                PropValue::StateBind { name } => (name.as_str(), swift_ident(name)),
                _ => return Err(CompileError::Internal("slider :bind must be a state binding".to_string())),
            };
            let is_int = matches!(env.get(raw_state_name), Some(ValueType::Int));
            let min_expr = match node.prop("min") {
                Some(p) => emit_dimension_prop(ctx, &p.value, env)?,
                None => "0".to_string(),
            };
            let max_expr = match node.prop("max") {
                Some(p) => emit_dimension_prop(ctx, &p.value, env)?,
                None => "100".to_string(),
            };
            let binding_expr = if is_int {
                format!(
                    "Binding(get: {{ Double({state_ident}) }}, set: {{ {state_ident} = Int($0.rounded()) }})"
                )
            } else if app.find_state(raw_state_name).is_some() {
                format!("$refinelStore.{state_ident}")
            } else {
                format!("${state_ident}")
            };
            if let Some(step) = node.prop("step") {
                let step_expr = emit_dimension_prop(ctx, &step.value, env)?;
                let _ = writeln!(
                    out,
                    "{pad}Slider(value: {binding_expr}, in: Double({min_expr})...Double({max_expr}), step: Double({step_expr}))"
                );
            } else {
                let _ = writeln!(
                    out,
                    "{pad}Slider(value: {binding_expr}, in: Double({min_expr})...Double({max_expr}))"
                );
            }
            if let Some(accent) = node.prop("accent") {
                let accent_val = emit_color_prop(app, &accent.value)?;
                let _ = writeln!(out, "{pad}    .tint({accent_val})");
            }
            emit_frame_modifier(out, ctx, node, env, &format!("{pad}    "), is_root)?;
            let _ = writeln!(out, "{pad}    .id({view_id_expr})");
            emit_anim(out, &format!("{pad}    "));
        }
        ViewKind::Select => {
            let bind_prop = node.prop("bind").ok_or_else(|| {
                CompileError::Internal("select node missing :bind".to_string())
            })?;
            let binding_expr = match &bind_prop.value {
                PropValue::StateBind { name } => {
                    let ident = swift_ident(name);
                    if app.find_state(name).is_some() {
                        format!("$refinelStore.{ident}")
                    } else {
                        format!("${ident}")
                    }
                }
                _ => return Err(CompileError::Internal("select :bind must be a state binding".to_string())),
            };
            let options_expr = match node.prop("options").map(|p| &p.value) {
                Some(PropValue::Expr { expr, .. }) => emit_expr(
                    expr,
                    env,
                    Some(&ValueType::List(Box::new(ValueType::String))),
                    true,
                    ctx,
                )?,
                _ => "[]".to_string(),
            };
            let _ = writeln!(out, "{pad}Picker(\"\", selection: {binding_expr}) {{");
            let _ = writeln!(out, "{pad}    ForEach({options_expr}, id: \\.self) {{ option in");
            let _ = writeln!(out, "{pad}        Text(option).tag(option)");
            let _ = writeln!(out, "{pad}    }}");
            let _ = writeln!(out, "{pad}}}");
            let _ = writeln!(out, "{pad}    .pickerStyle(.menu)");
            emit_frame_modifier(out, ctx, node, env, &format!("{pad}    "), is_root)?;
            let _ = writeln!(out, "{pad}    .id({view_id_expr})");
            emit_anim(out, &format!("{pad}    "));
        }
        ViewKind::DatePicker => {
            let bind_prop = node.prop("bind").ok_or_else(|| {
                CompileError::Internal("date-picker node missing :bind".to_string())
            })?;
            let state_ident = match &bind_prop.value {
                PropValue::StateBind { name } => swift_ident(name),
                _ => return Err(CompileError::Internal("date-picker :bind must be a state binding".to_string())),
            };
            let _ = writeln!(out, "{pad}DatePicker(\"\", selection: Binding(");
            let _ = writeln!(out, "{pad}    get: {{");
            let _ = writeln!(out, "{pad}        let fmt = DateFormatter()");
            let _ = writeln!(out, "{pad}        fmt.dateFormat = \"yyyy-MM-dd\"");
            let _ = writeln!(out, "{pad}        return fmt.date(from: {state_ident}) ?? Date()");
            let _ = writeln!(out, "{pad}    }},");
            let _ = writeln!(out, "{pad}    set: {{ newDate in");
            let _ = writeln!(out, "{pad}        let fmt = DateFormatter()");
            let _ = writeln!(out, "{pad}        fmt.dateFormat = \"yyyy-MM-dd\"");
            let _ = writeln!(out, "{pad}        {state_ident} = fmt.string(from: newDate)");
            let _ = writeln!(out, "{pad}    }}");
            let _ = writeln!(out, "{pad}), displayedComponents: .date)");
            let _ = writeln!(out, "{pad}    .labelsHidden()");
            emit_frame_modifier(out, ctx, node, env, &format!("{pad}    "), is_root)?;
            let _ = writeln!(out, "{pad}    .id({view_id_expr})");
            emit_anim(out, &format!("{pad}    "));
        }
        ViewKind::Spinner => {
            let size = match node.prop("size") {
                Some(p) => emit_dimension_prop(ctx, &p.value, env)?,
                None => "24".to_string(),
            };
            let _ = writeln!(out, "{pad}ProgressView()");
            let _ = writeln!(out, "{pad}    .progressViewStyle(.circular)");
            if let Some(color) = node.prop("color") {
                let c_val = emit_color_prop(app, &color.value)?;
                let _ = writeln!(out, "{pad}    .tint({c_val})");
            }
            let _ = writeln!(out, "{pad}    .frame(width: {size}, height: {size})");
            let _ = writeln!(out, "{pad}    .id({view_id_expr})");
            emit_anim(out, &format!("{pad}    "));
        }
        ViewKind::Divider => {
            let vertical = prop_keyword(node, "orientation") == Some("vertical");
            let thickness = match node.prop("thickness") {
                Some(p) => emit_dimension_prop(ctx, &p.value, env)?,
                None => "1".to_string(),
            };
            let color = match node.prop("color") {
                Some(p) => emit_color_prop(app, &p.value)?,
                None => "Color.secondary.opacity(0.25)".to_string(),
            };
            let _ = writeln!(out, "{pad}Rectangle()");
            let _ = writeln!(out, "{pad}    .fill({color})");
            if vertical {
                let _ = writeln!(out, "{pad}    .frame(width: {thickness})");
            } else {
                let _ = writeln!(out, "{pad}    .frame(height: {thickness})");
            }
            let _ = writeln!(out, "{pad}    .id({view_id_expr})");
            emit_anim(out, &format!("{pad}    "));
        }
        ViewKind::Spacer => {
            let _ = writeln!(out, "{pad}Spacer(minLength: 0)");
            emit_frame_modifier(out, ctx, node, env, &format!("{pad}    "), false)?;
            let _ = writeln!(out, "{pad}    .id({view_id_expr})");
        }
        ViewKind::If => {
            let cond = node.condition.as_ref().ok_or_else(|| {
                CompileError::Internal("if view node missing condition".to_string())
            })?;
            let cond_code = emit_expr(cond, env, Some(&ValueType::Bool), true, ctx)?;
            let group_ctor = if swift_shadows_type(app, "Group") {
                "SwiftUI.Group"
            } else {
                "Group"
            };
            let _ = writeln!(out, "{pad}{group_ctor} {{");
            let _ = writeln!(out, "{pad}    if {cond_code} {{");
            emit_view_node(
                out,
                ctx,
                &node.children[0],
                env,
                actions,
                indent + 2,
                is_root,
                loop_counter,
                loop_entries,
            )?;
            if let Some(else_node) = node.children.get(1) {
                let _ = writeln!(out, "{pad}    }} else {{");
                emit_view_node(
                    out,
                    ctx,
                    else_node,
                    env,
                    actions,
                    indent + 2,
                    is_root,
                    loop_counter,
                    loop_entries,
                )?;
            }
            let _ = writeln!(out, "{pad}    }}");
            let _ = writeln!(out, "{pad}}}");
            let _ = writeln!(out, "{pad}.id({view_id_expr})");
            emit_anim(out, &pad);
        }
        ViewKind::For => {
            let for_loop = node.for_loop.as_ref().ok_or_else(|| {
                CompileError::Internal("for view node missing for_loop".to_string())
            })?;
            let body = node.children.first().ok_or_else(|| {
                CompileError::Internal("for view node missing body child".to_string())
            })?;
            let items_ty = infer_expr_type(ctx.app, ctx.screen, &for_loop.items, env, None);
            let elem_ty = match &items_ty {
                Some(ValueType::List(inner)) => Some((**inner).clone()),
                _ => None,
            };
            let items_code = emit_expr(&for_loop.items, env, items_ty.as_ref(), true, ctx)?;
            let item_ident = swift_ident(&for_loop.item_name);

            let mut loop_env = env.clone();
            if let Some(ty) = &elem_ty {
                loop_env.insert(for_loop.item_name.as_str(), ty.clone());
            }

            let entry_idx = *loop_counter;
            *loop_counter += 1;
            let entry_var = format!("__entry{entry_idx}");

            let data_expr = if let Some(key_expr) = &for_loop.key {
                let key_code = emit_expr(key_expr, &loop_env, None, true, ctx)?;
                let param_sig = match &elem_ty {
                    Some(t) => format!("({item_ident}: {})", swift_type(t)),
                    None => item_ident.clone(),
                };
                format!("RefinelRuntime.keyedItems({items_code}, {{ {param_sig} in {key_code} }})")
            } else {
                format!("RefinelRuntime.indexedItems({items_code})")
            };

            let mut next_entries = loop_entries.to_vec();
            next_entries.push(entry_var.clone());

            let foreach_ctor = if swift_shadows_type(app, "ForEach") {
                "SwiftUI.ForEach"
            } else {
                "ForEach"
            };
            let _ = writeln!(out, "{pad}{foreach_ctor}({data_expr}) {{ {entry_var} in");
            let _ = writeln!(out, "{pad}    let {item_ident} = {entry_var}.value");
            emit_view_node(
                out,
                ctx,
                body,
                &loop_env,
                actions,
                indent + 1,
                false,
                loop_counter,
                &next_entries,
            )?;
            let _ = writeln!(out, "{pad}}}");
        }
    }

    Ok(())
}

fn emit_swift_view_id(node_id: &str, loop_entries: &[String]) -> String {
    if loop_entries.is_empty() {
        return swift_string_literal(node_id);
    }
    let mut out = String::from("\"");
    push_swift_escaped(&mut out, node_id);
    for entry in loop_entries {
        let _ = write!(out, "#\\({entry}.id)");
    }
    out.push('"');
    out
}

#[allow(clippy::too_many_arguments)]
fn emit_swift_stack_children(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    children: &[ViewNode],
    justify: Option<MainAxisJustify>,
    env: &HashMap<&str, ValueType>,
    actions: &HashMap<&str, &ActionDecl>,
    indent: usize,
    loop_counter: &mut usize,
    loop_entries: &[String],
) -> Result<(), CompileError> {
    let pad = "    ".repeat(indent);
    if children.is_empty() {
        let _ = writeln!(out, "{pad}EmptyView()");
        return Ok(());
    }
    let outer_spacers = matches!(
        justify,
        Some(MainAxisJustify::SpaceAround | MainAxisJustify::SpaceEvenly)
    );
    let inner_spacers = matches!(
        justify,
        Some(
            MainAxisJustify::SpaceBetween
                | MainAxisJustify::SpaceAround
                | MainAxisJustify::SpaceEvenly
        )
    );
    if outer_spacers {
        let _ = writeln!(out, "{pad}Spacer(minLength: 0)");
    }
    for (idx, child) in children.iter().enumerate() {
        if inner_spacers && idx > 0 {
            let _ = writeln!(out, "{pad}Spacer(minLength: 0)");
        }
        emit_view_node(
            out,
            ctx,
            child,
            env,
            actions,
            indent,
            false,
            loop_counter,
            loop_entries,
        )?;
    }
    if outer_spacers {
        let _ = writeln!(out, "{pad}Spacer(minLength: 0)");
    }
    Ok(())
}

fn swift_scroll_axes(scroll: ScrollAxis) -> &'static str {
    match scroll {
        ScrollAxis::Vertical => ".vertical",
        ScrollAxis::Horizontal => ".horizontal",
        ScrollAxis::Both => "[.horizontal, .vertical]",
        ScrollAxis::None => ".vertical",
    }
}

fn swift_container_wrap(node: &ViewNode) -> bool {
    match node.prop("wrap").map(|p| &p.value) {
        Some(PropValue::Literal(LiteralValue::Bool(b))) => *b,
        Some(PropValue::Literal(LiteralValue::Keyword(kw))) => {
            kw.trim().trim_start_matches(':').eq_ignore_ascii_case("wrap")
        }
        _ => false,
    }
}

fn emit_swift_padding_modifiers(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    pad: &str,
    default_padding: Option<&str>,
) -> Result<(), CompileError> {
    let px = node.prop("padding-x");
    let py = node.prop("padding-y");
    let base = node.prop("padding");
    if px.is_some() || py.is_some() {
        let x_val = match px.or(base) {
            Some(p) => emit_dimension_prop(ctx, &p.value, env)?,
            None => "0".to_string(),
        };
        let y_val = match py.or(base) {
            Some(p) => emit_dimension_prop(ctx, &p.value, env)?,
            None => "0".to_string(),
        };
        let _ = writeln!(out, "{pad}.padding(.horizontal, {x_val})");
        let _ = writeln!(out, "{pad}.padding(.vertical, {y_val})");
    } else if let Some(p) = base {
        let p_val = emit_dimension_prop(ctx, &p.value, env)?;
        let _ = writeln!(out, "{pad}.padding({p_val})");
    } else if let Some(default_pad) = default_padding {
        let _ = writeln!(out, "{pad}.padding({default_pad})");
    }
    Ok(())
}

fn emit_swift_margin_modifiers(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    pad: &str,
) -> Result<(), CompileError> {
    let mx = node.prop("margin-x");
    let my = node.prop("margin-y");
    let base = node.prop("margin");
    if mx.is_some() || my.is_some() {
        if let Some(p) = mx.or(base) {
            let v = emit_dimension_prop(ctx, &p.value, env)?;
            let _ = writeln!(out, "{pad}.padding(.horizontal, {v})");
        }
        if let Some(p) = my.or(base) {
            let v = emit_dimension_prop(ctx, &p.value, env)?;
            let _ = writeln!(out, "{pad}.padding(.vertical, {v})");
        }
    } else if let Some(m) = base {
        let m_val = emit_dimension_prop(ctx, &m.value, env)?;
        let _ = writeln!(out, "{pad}.padding({m_val})");
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn emit_container_modifiers(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    actions: &HashMap<&str, &ActionDecl>,
    node_id: &str,
    pad: &str,
    is_root: bool,
) -> Result<(), CompileError> {
    if container_needs_parent_size(node) {
        let frame_alignment = match node.kind {
            ViewKind::VStack | ViewKind::HStack | ViewKind::ZStack | ViewKind::Box | ViewKind::Grid => {
                Some(AlignAnchor::from_keyword_for_kind(
                    node.kind,
                    prop_keyword(node, "align"),
                ))
            }
            _ => None,
        };
        let alignment = frame_alignment
            .map(|anchor| format!("alignment: {}", swift_alignment(anchor)))
            .unwrap_or_default();
        if alignment.is_empty() {
            let _ = writeln!(out, "{pad}.refinelProvideParentSize()");
        } else {
            let _ = writeln!(out, "{pad}.refinelProvideParentSize({alignment})");
        }
    }
    emit_swift_padding_modifiers(out, ctx, node, env, pad, Some("0"))?;

    emit_frame_modifier(out, ctx, node, env, pad, is_root)?;

    if let Some(bg) = node.prop("bg") {
        let bg_val = emit_color_prop(ctx.app, &bg.value)?;
        let _ = writeln!(out, "{pad}.background({bg_val})");
    }

    let rad_val = match node.prop("radius") {
        Some(rad) => emit_dimension_prop(ctx, &rad.value, env)?,
        None => "0".to_string(),
    };
    if node.prop("radius").is_some() {
        let _ = writeln!(
            out,
            "{pad}.clipShape(RoundedRectangle(cornerRadius: {rad_val}, style: .continuous))"
        );
    }
    emit_shadow_modifier(out, ctx, node, env, pad)?;
    emit_border_overlay(out, ctx, node, env, pad, &rad_val)?;
    let tap_targets = ctx
        .screen
        .map(|screen| refinel_core::collect_animation_trigger_targets(&screen.view, "tap", node_id))
        .unwrap_or_default();
    let tap_action = node.prop("on-tap").and_then(|tap| match &tap.value {
        PropValue::ActionCall { name, args } => Some((name.as_str(), args.as_slice())),
        _ => None,
    });
    if tap_action.is_some() || !tap_targets.is_empty() {
        let _ = writeln!(out, "{pad}.contentShape(Rectangle())");
        let _ = writeln!(out, "{pad}.onTapGesture {{");
        if let Some((name, args)) = tap_action {
            let action_decl = actions.get(name).copied();
            let is_async = action_decl
                .is_some_and(|a| a.is_async() || stmt_contains_async_capability(&a.body));
            let method = swift_action_call_target(ctx.app, ctx.screen, name);
            let mut call_args = Vec::with_capacity(args.len());
            for (idx, arg) in args.iter().enumerate() {
                let expected = action_decl
                    .and_then(|a| a.params.get(idx))
                    .and_then(|p| p.ty.as_ref());
                call_args.push(emit_expr_coerced(arg, env, expected, ctx)?);
            }
            let call = format!("{method}({})", call_args.join(", "));
            if is_async {
                let task_ctor = if swift_shadows_concurrency_task(ctx.app) {
                    "_Concurrency.Task"
                } else {
                    "Task"
                };
                let _ = writeln!(out, "{pad}    {task_ctor} {{");
                let _ = writeln!(out, "{pad}        await {call}");
                let _ = writeln!(out, "{pad}    }}");
            } else {
                let _ = writeln!(out, "{pad}    {call}");
            }
        }
        for target in &tap_targets {
            let _ = writeln!(
                out,
                "{pad}    __refinelMotionReplay[{}, default: 0] += 1",
                swift_string_literal(target)
            );
        }
        let _ = writeln!(out, "{pad}}}");
    }
    emit_swift_margin_modifiers(out, ctx, node, env, pad)?;

    Ok(())
}

fn emit_border_overlay(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    pad: &str,
    radius_expr: &str,
) -> Result<(), CompileError> {
    let Some(border) = node.prop("border") else {
        return Ok(());
    };
    let width = emit_dimension_prop(ctx, &border.value, env)?;
    let color = match node.prop("border-color") {
        Some(c) => emit_color_prop(ctx.app, &c.value)?,
        None => ".primary".to_string(),
    };
    let _ = writeln!(
        out,
        "{pad}.overlay(RoundedRectangle(cornerRadius: {radius_expr}, style: .continuous).strokeBorder({color}, lineWidth: {width}))"
    );
    Ok(())
}

fn emit_shadow_modifier(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    pad: &str,
) -> Result<(), CompileError> {
    let Some(prop) = node.prop("shadow") else {
        return Ok(());
    };
    let alpha_expr = match &prop.value {
        PropValue::Literal(LiteralValue::Int(i)) => {
            let alpha = refinel_core::shadow_alpha(*i as f64);
            if alpha <= 0.0 {
                return Ok(());
            }
            format_number(alpha)
        }
        PropValue::Literal(LiteralValue::Float(f)) => {
            let alpha = refinel_core::shadow_alpha(*f);
            if alpha <= 0.0 {
                return Ok(());
            }
            format_number(alpha)
        }
        PropValue::Expr { expr, .. } => {
            let code = emit_expr(expr, env, None, true, ctx)?;
            format!("Swift.min(Swift.max(Double({code}) / 100.0, 0.0), 1.0)")
        }
        _ => {
            return Err(CompileError::Internal(
                "invalid shadow property value".to_string(),
            ));
        }
    };
    let _ = writeln!(
        out,
        "{pad}.shadow(color: Color.black.opacity({alpha_expr}), radius: {}, x: 0, y: {})",
        format_number(refinel_core::SHADOW_BLUR_RADIUS),
        format_number(refinel_core::SHADOW_OFFSET_Y)
    );
    Ok(())
}

fn emit_aspect_ratio_expr(
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
) -> Result<Option<String>, CompileError> {
    let Some(prop) = node.prop("aspect-ratio") else {
        return Ok(None);
    };
    let expr = match &prop.value {
        PropValue::Literal(LiteralValue::Int(i)) => format!("CGFloat({})", (*i).max(1)),
        PropValue::Literal(LiteralValue::Float(f)) => {
            format!("CGFloat({})", format_swift_float(*f))
        }
        PropValue::Literal(LiteralValue::Str(s)) => {
            let ratio = parse_aspect_ratio_str(s).unwrap_or(1.0);
            format!("CGFloat({})", format_swift_float(ratio))
        }
        PropValue::Expr { expr, .. } => {
            let code = emit_expr(expr, env, None, true, ctx)?;
            format!("CGFloat(Swift.max(Double({code}), 0.0001))")
        }
        _ => return Ok(None),
    };
    Ok(Some(expr))
}

fn emit_frame_modifier(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    pad: &str,
    is_root: bool,
) -> Result<(), CompileError> {
    emit_frame_modifier_inner(out, ctx, node, env, pad, is_root, false)
}

fn emit_frame_modifier_inner(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    pad: &str,
    is_root: bool,
    skip_aspect_ratio: bool,
) -> Result<(), CompileError> {
    let frame_alignment = match node.kind {
        ViewKind::VStack | ViewKind::HStack | ViewKind::ZStack | ViewKind::Box | ViewKind::Grid => {
            Some(AlignAnchor::from_keyword_for_kind(
                node.kind,
                prop_keyword(node, "align"),
            ))
        }
        _ => None,
    };
    let alignment_arg = frame_alignment
        .filter(|anchor| !anchor.is_center())
        .map(|anchor| format!(", alignment: {}", swift_alignment(anchor)));

    if is_root {
        let alignment = alignment_arg.unwrap_or_default();
        let _ = writeln!(
            out,
            "{pad}.frame(maxWidth: .infinity, maxHeight: .infinity{alignment})"
        );
        return Ok(());
    }

    if !skip_aspect_ratio
        && let Some(ratio) = emit_aspect_ratio_expr(ctx, node, env)?
    {
        let alignment = alignment_arg.clone().unwrap_or_default();
        let _ = writeln!(
            out,
            "{pad}.frame(maxWidth: .infinity, maxHeight: .infinity{alignment})"
        );
        let _ = writeln!(out, "{pad}.aspectRatio({ratio}, contentMode: .fit)");
    }

    let width_percent = node.prop("width").and_then(|p| p.percent());
    let height_percent = node.prop("height").and_then(|p| p.percent());
    let width_fill = node.prop("width").is_some_and(|p| p.is_fill())
        || (node.kind == ViewKind::Grid && node.prop("width").is_none());
    let height_fill = node.prop("height").is_some_and(|p| p.is_fill());
    let width = if width_fill || width_percent.is_some() {
        None
    } else {
        node.prop("width")
            .map(|p| emit_dimension_prop(ctx, &p.value, env))
            .transpose()?
    };
    let height = if height_fill || height_percent.is_some() {
        None
    } else {
        node.prop("height")
            .map(|p| emit_dimension_prop(ctx, &p.value, env))
            .transpose()?
    };

    let mut frame_args = Vec::new();
    let mixed_fill_and_fixed =
        (width_fill || height_fill) && (width.is_some() || height.is_some());
    if mixed_fill_and_fixed {
        if width_fill {
            frame_args.push("maxWidth: .infinity".to_string());
        } else if let Some(w) = width {
            frame_args.push(format!("minWidth: {w}"));
            frame_args.push(format!("maxWidth: {w}"));
        }
        if height_fill {
            frame_args.push("maxHeight: .infinity".to_string());
        } else if let Some(h) = height {
            frame_args.push(format!("minHeight: {h}"));
            frame_args.push(format!("maxHeight: {h}"));
        }
    } else {
        if width_fill {
            frame_args.push("maxWidth: .infinity".to_string());
        } else if let Some(w) = width {
            frame_args.push(format!("width: {w}"));
        }
        if height_fill {
            frame_args.push("maxHeight: .infinity".to_string());
        } else if let Some(h) = height {
            frame_args.push(format!("height: {h}"));
        }
    }
    if !frame_args.is_empty() {
        let alignment = alignment_arg.clone().unwrap_or_default();
        let _ = writeln!(out, "{pad}.frame({}{alignment})", frame_args.join(", "));
    }
    if width_percent.is_some() || height_percent.is_some() {
        let width_expr = width_percent
            .map(format_number)
            .unwrap_or_else(|| "nil".to_string());
        let height_expr = height_percent
            .map(format_number)
            .unwrap_or_else(|| "nil".to_string());
        let alignment = alignment_arg.clone().unwrap_or_default();
        let _ = writeln!(
            out,
            "{pad}.refinelPercentSize(widthPercent: {width_expr}, heightPercent: {height_expr}{alignment})"
        );
    }

    let min_w_pct = node.prop("min-width").and_then(|p| p.percent());
    let max_w_pct = node.prop("max-width").and_then(|p| p.percent());
    let min_h_pct = node.prop("min-height").and_then(|p| p.percent());
    let max_h_pct = node.prop("max-height").and_then(|p| p.percent());
    let min_w = if min_w_pct.is_some() {
        None
    } else {
        node.prop("min-width")
            .map(|p| emit_dimension_prop(ctx, &p.value, env))
            .transpose()?
    };
    let max_w = if max_w_pct.is_some() {
        None
    } else {
        node.prop("max-width")
            .map(|p| emit_dimension_prop(ctx, &p.value, env))
            .transpose()?
    };
    let min_h = if min_h_pct.is_some() {
        None
    } else {
        node.prop("min-height")
            .map(|p| emit_dimension_prop(ctx, &p.value, env))
            .transpose()?
    };
    let max_h = if max_h_pct.is_some() {
        None
    } else {
        node.prop("max-height")
            .map(|p| emit_dimension_prop(ctx, &p.value, env))
            .transpose()?
    };

    let mut constraint_args = Vec::new();
    if let Some(v) = min_w {
        constraint_args.push(format!("minWidth: {v}"));
    }
    if let Some(v) = max_w {
        constraint_args.push(format!("maxWidth: {v}"));
    }
    if let Some(v) = min_h {
        constraint_args.push(format!("minHeight: {v}"));
    }
    if let Some(v) = max_h {
        constraint_args.push(format!("maxHeight: {v}"));
    }
    if !constraint_args.is_empty() {
        let alignment = alignment_arg.clone().unwrap_or_default();
        let _ = writeln!(out, "{pad}.frame({}{alignment})", constraint_args.join(", "));
    }
    if min_w_pct.is_some() || max_w_pct.is_some() || min_h_pct.is_some() || max_h_pct.is_some() {
        let mut pct_args = Vec::new();
        if let Some(v) = min_w_pct {
            pct_args.push(format!("minWidthPercent: {}", format_number(v)));
        }
        if let Some(v) = max_w_pct {
            pct_args.push(format!("maxWidthPercent: {}", format_number(v)));
        }
        if let Some(v) = min_h_pct {
            pct_args.push(format!("minHeightPercent: {}", format_number(v)));
        }
        if let Some(v) = max_h_pct {
            pct_args.push(format!("maxHeightPercent: {}", format_number(v)));
        }
        let alignment = alignment_arg.unwrap_or_default();
        let _ = writeln!(
            out,
            "{pad}.refinelSizeConstraints({}{alignment})",
            pct_args.join(", ")
        );
    }

    Ok(())
}

fn swift_horizontal_alignment(align: AxisAlign) -> &'static str {
    match align {
        AxisAlign::Start => ".leading",
        AxisAlign::Center => ".center",
        AxisAlign::End => ".trailing",
    }
}

fn swift_vertical_alignment(align: AxisAlign) -> &'static str {
    match align {
        AxisAlign::Start => ".top",
        AxisAlign::Center => ".center",
        AxisAlign::End => ".bottom",
    }
}

fn swift_alignment(anchor: AlignAnchor) -> &'static str {
    match (anchor.horizontal, anchor.vertical) {
        (AxisAlign::Start, AxisAlign::Center) => ".leading",
        (AxisAlign::End, AxisAlign::Center) => ".trailing",
        (AxisAlign::Center, AxisAlign::Start) => ".top",
        (AxisAlign::Center, AxisAlign::End) => ".bottom",
        (AxisAlign::Start, AxisAlign::Start) => ".topLeading",
        (AxisAlign::End, AxisAlign::Start) => ".topTrailing",
        (AxisAlign::Start, AxisAlign::End) => ".bottomLeading",
        (AxisAlign::End, AxisAlign::End) => ".bottomTrailing",
        _ => ".center",
    }
}

fn emit_color_prop(app: &App, val: &PropValue) -> Result<String, CompileError> {
    match val {
        PropValue::TokenRef {
            category: TokenCategory::Color,
            name,
            raw,
        } => {
            if app.tokens.find_color(name).is_none() {
                return Err(CompileError::Internal(format!(
                    "unknown color token '{raw}'"
                )));
            }
            Ok(format!(
                "RefinelTokens.{}",
                token_ident(TokenCategory::Color, name)
            ))
        }
        PropValue::Literal(LiteralValue::Str(hex)) => Ok(format!(
            "RefinelTokens.hexColor({})",
            swift_string_literal(hex)
        )),
        _ => Err(CompileError::Internal(
            "invalid color property value".to_string(),
        )),
    }
}

fn emit_dimension_prop(
    ctx: &EmitCtx<'_>,
    val: &PropValue,
    env: &HashMap<&str, ValueType>,
) -> Result<String, CompileError> {
    match val {
        PropValue::Literal(LiteralValue::Int(i)) => Ok(i.to_string()),
        PropValue::Literal(LiteralValue::Float(f)) => Ok(format_number(*f)),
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
            Ok(format!("CGFloat({code})"))
        }
        _ => Err(CompileError::Internal(
            "invalid dimension property value".to_string(),
        )),
    }
}

fn emit_string_prop(
    ctx: &EmitCtx<'_>,
    val: &PropValue,
    env: &HashMap<&str, ValueType>,
) -> Result<String, CompileError> {
    match val {
        PropValue::Literal(LiteralValue::Str(s)) => Ok(swift_string_literal(s)),
        PropValue::Expr { expr, .. } => emit_expr(expr, env, Some(&ValueType::String), true, ctx),
        _ => Err(CompileError::Internal(
            "invalid string property value".to_string(),
        )),
    }
}

fn emit_swift_pattern<'a>(
    pattern: &'a Pattern,
    scrut_ty: Option<&ValueType>,
    arm_env: &mut HashMap<&'a str, ValueType>,
    app: &App,
) -> String {
    match pattern {
        Pattern::Wildcard(_) => "default:".to_string(),
        Pattern::Binding(name, _) => {
            if let Some(ty) = scrut_ty {
                arm_env.insert(name.as_str(), ty.clone());
            }
            format!("case let {}:", swift_ident(name))
        }
        Pattern::Int(i, _) => format!("case {i}:"),
        Pattern::Bool(b, _) => format!("case {b}:"),
        Pattern::Str(s, _) => format!("case {}:", swift_string_literal(s)),
        Pattern::None(_) => "case .none:".to_string(),
        Pattern::Some { inner, .. } => {
            if let Some(ValueType::Option(t)) = scrut_ty
                && let Some(name) = inner.binding_name()
            {
                arm_env.insert(name, (**t).clone());
            }
            match inner.binding_name() {
                Some(name) => format!("case .some(let {}):", swift_ident(name)),
                None => "case .some(_):".to_string(),
            }
        }
        Pattern::Ok { inner, .. } => {
            if let Some(ValueType::Result { ok, .. }) = scrut_ty
                && let Some(name) = inner.binding_name()
            {
                arm_env.insert(name, (**ok).clone());
            }
            match inner.binding_name() {
                Some(name) => format!("case .ok(let {}):", swift_ident(name)),
                None => "case .ok(_):".to_string(),
            }
        }
        Pattern::Err { inner, .. } => {
            if let Some(ValueType::Result { err, .. }) = scrut_ty
                && let Some(name) = inner.binding_name()
            {
                arm_env.insert(name, (**err).clone());
            }
            match inner.binding_name() {
                Some(name) => format!("case .err(let {}):", swift_ident(name)),
                None => "case .err(_):".to_string(),
            }
        }
        Pattern::EnumVariant {
            enum_name,
            variant,
            payload,
            ..
        } => {
            let vname = swift_ident(variant);
            if let Some(en) = app.find_enum(enum_name)
                && let Some(v_decl) = en.find_variant(variant)
                && let (Some(p_ty), Some(pp)) = (&v_decl.payload, payload)
                && let Some(name) = pp.binding_name()
            {
                arm_env.insert(name, p_ty.clone());
            }
            match payload {
                None => format!("case .{vname}:"),
                Some(pp) => match pp.binding_name() {
                    Some(name) => format!("case .{vname}(let {}):", swift_ident(name)),
                    None => format!("case .{vname}(_):"),
                },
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
        return Ok(format!("Double({code})"));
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
        Expr::Float(f, _) => Ok(format_swift_float(*f)),
        Expr::Bool(b, _) => Ok(b.to_string()),
        Expr::Str(s, _) => Ok(swift_string_literal(s)),
        Expr::Var(name, _) => {
            if name == VIEWPORT_WIDTH_VAR {
                return Ok("refinelViewportWidth".to_string());
            }
            if name == VIEWPORT_HEIGHT_VAR {
                return Ok("refinelViewportHeight".to_string());
            }
            let ident = swift_ident(name);
            if let Some(prefix) = ctx.shared_store_prefix
                && ctx.app.find_state(name).is_some()
            {
                Ok(format!("{prefix}{ident}"))
            } else {
                Ok(ident)
            }
        }
        Expr::ListLiteral { items, elem_ty, .. } => {
            let resolved_elem = elem_ty.as_ref().or_else(|| match expected {
                Some(ValueType::List(inner)) => Some(inner.as_ref()),
                _ => None,
            });
            if items.is_empty() {
                if let Some(et) = resolved_elem {
                    return Ok(format!("[{}]()", swift_type(et)));
                }
                return Ok("[]".to_string());
            }
            let mut parts = Vec::with_capacity(items.len());
            for item in items {
                parts.push(emit_expr_coerced(item, env, resolved_elem, ctx)?);
            }
            Ok(format!("[{}]", parts.join(", ")))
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
                args.push(format!("{}: {val_code}", swift_ident(&f_decl.name)));
            }
            Ok(format!(
                "{}({})",
                swift_type_ident(&rec.name),
                args.join(", ")
            ))
        }
        Expr::FieldAccess { target, field, .. } => {
            let t_code = emit_expr(target, env, None, false, ctx)?;
            Ok(format!("{t_code}.{}", swift_ident(field)))
        }
        Expr::RecordUpdate { base, updates, .. } => {
            let base_ty = infer_expr_type(ctx.app, ctx.screen, base, env, expected);
            let rec = match &base_ty {
                Some(ValueType::Named(n)) => ctx.app.find_record(n),
                _ => None,
            };
            let base_code = emit_expr(base, env, base_ty.as_ref(), true, ctx)?;
            let ret_ann = base_ty
                .as_ref()
                .map(|t| format!(" () -> {} in", swift_type(t)))
                .unwrap_or_default();
            let mut stmts = vec![format!("var __r = {base_code}")];
            for u in updates {
                let f_ty = rec.and_then(|r| r.find_field(&u.name)).map(|f| &f.ty);
                let val_code = emit_expr_coerced(&u.value, env, f_ty, ctx)?;
                stmts.push(format!("__r.{} = {val_code}", swift_ident(&u.name)));
            }
            stmts.push("return __r".to_string());
            Ok(format!("{{{ret_ann} {} }}()", stmts.join("; ")))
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
            let ty_ident = swift_type_ident(&en.name);
            let var_ident = swift_ident(&v_decl.name);
            match (&v_decl.payload, payload) {
                (None, None) => Ok(format!("{ty_ident}.{var_ident}")),
                (Some(p_ty), Some(p_expr)) => {
                    let p_code = emit_expr_coerced(p_expr, env, Some(p_ty), ctx)?;
                    Ok(format!("{ty_ident}.{var_ident}({p_code})"))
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
            let inner_ty = infer_expr_type(ctx.app, ctx.screen, inner, env, exp_inner);
            let inner_code = emit_expr_coerced(inner, env, exp_inner, ctx)?;
            match inner_ty.as_ref().or(exp_inner) {
                Some(t) => Ok(format!("Optional<{}>.some({inner_code})", swift_type(t))),
                None => Ok(format!("Optional.some({inner_code})")),
            }
        }
        Expr::None { ty, .. } => {
            let inner = ty.as_ref().or_else(|| match expected {
                Some(ValueType::Option(t)) => Some(t.as_ref()),
                _ => None,
            });
            match inner {
                Some(t) => Ok(format!("Optional<{}>.none", swift_type(t))),
                None => Ok("nil".to_string()),
            }
        }
        Expr::Ok(inner, _) => {
            let (exp_ok, exp_err) = match expected {
                Some(ValueType::Result { ok, err }) => (Some(ok.as_ref()), Some(err.as_ref())),
                _ => (None, None),
            };
            let inner_code = emit_expr_coerced(inner, env, exp_ok, ctx)?;
            let ok_ty = exp_ok
                .cloned()
                .or_else(|| infer_expr_type(ctx.app, ctx.screen, inner, env, None));
            match (ok_ty, exp_err) {
                (Some(ot), Some(et)) => Ok(format!(
                    "RefinelResult<{}, {}>.ok({inner_code})",
                    swift_type(&ot),
                    swift_type(et)
                )),
                _ => Ok(format!(".ok({inner_code})")),
            }
        }
        Expr::Err(inner, _) => {
            let (exp_ok, exp_err) = match expected {
                Some(ValueType::Result { ok, err }) => (Some(ok.as_ref()), Some(err.as_ref())),
                _ => (None, None),
            };
            let inner_code = emit_expr_coerced(inner, env, exp_err, ctx)?;
            let err_ty = exp_err
                .cloned()
                .or_else(|| infer_expr_type(ctx.app, ctx.screen, inner, env, None));
            match (exp_ok, err_ty) {
                (Some(ot), Some(et)) => Ok(format!(
                    "RefinelResult<{}, {}>.err({inner_code})",
                    swift_type(ot),
                    swift_type(&et)
                )),
                _ => Ok(format!(".err({inner_code})")),
            }
        }
        Expr::Let { bindings, body, .. } => {
            let mut local_env = env.clone();
            let mut stmts = Vec::with_capacity(bindings.len() + 1);
            for b in bindings {
                let b_ty = infer_expr_type(ctx.app, ctx.screen, &b.value, &local_env, None);
                let b_code = emit_expr(&b.value, &local_env, b_ty.as_ref(), true, ctx)?;
                stmts.push(format!("let {} = {b_code}", swift_ident(&b.name)));
                if let Some(ty) = b_ty {
                    local_env.insert(b.name.as_str(), ty);
                }
            }
            let ret_ty = expected
                .cloned()
                .or_else(|| infer_expr_type(ctx.app, ctx.screen, body, &local_env, None));
            let body_code = emit_expr_coerced(body, &local_env, ret_ty.as_ref(), ctx)?;
            stmts.push(format!("return {body_code}"));
            let ret_ann = ret_ty
                .as_ref()
                .map(|t| format!(" () -> {} in", swift_type(t)))
                .unwrap_or_default();
            Ok(format!("{{{ret_ann} {} }}()", stmts.join("; ")))
        }
        Expr::Match {
            scrutinee, arms, ..
        } => {
            let scrut_ty = infer_expr_type(ctx.app, ctx.screen, scrutinee, env, None);
            let scrut_code = emit_expr(scrutinee, env, scrut_ty.as_ref(), true, ctx)?;
            let ret_ty = expected
                .cloned()
                .or_else(|| infer_expr_type(ctx.app, ctx.screen, expr, env, expected));
            let ret_ann = ret_ty
                .as_ref()
                .map(|t| format!(" () -> {} in", swift_type(t)))
                .unwrap_or_default();
            let mut cases = Vec::with_capacity(arms.len());
            for arm in arms {
                let mut arm_env = env.clone();
                let pat =
                    emit_swift_pattern(&arm.pattern, scrut_ty.as_ref(), &mut arm_env, ctx.app);
                let body_code = emit_expr_coerced(&arm.body, &arm_env, ret_ty.as_ref(), ctx)?;
                cases.push(format!("{pat} return {body_code}"));
            }
            Ok(format!(
                "{{{ret_ann} switch {scrut_code} {{ {} }} }}()",
                cases.join(" ")
            ))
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
                    l_code = format!("Double({l_code})");
                }
                if rt == Some(ValueType::Int) {
                    r_code = format!("Double({r_code})");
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
                    Expr::Str(s, _) => {
                        push_swift_escaped(&mut out, s);
                    }
                    other => {
                        let inner = emit_expr(other, env, None, true, ctx)?;
                        let _ = write!(out, "\\({inner})");
                    }
                }
            }
            out.push('"');
            Ok(out)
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
            let c = emit_expr(cond, env, Some(&ValueType::Bool), false, ctx)?;
            let t = emit_expr_coerced(then_expr, env, branch_ty.as_ref(), ctx)?;
            let e = emit_expr_coerced(else_expr, env, branch_ty.as_ref(), ctx)?;
            let s = format!("{c} ? {t} : {e}");
            Ok(if top_level { s } else { format!("({s})") })
        }
        Expr::CallCapability {
            capability, args, ..
        } => match capability.as_str() {
            "clipboard/copy" => {
                let arg0 = args.first().ok_or_else(|| {
                    CompileError::Internal("clipboard/copy requires 1 argument".to_string())
                })?;
                let arg_code = emit_expr(arg0, env, Some(&ValueType::String), true, ctx)?;
                let call = format!("RefinelClipboard.copy({arg_code})");
                Ok(if ctx.auto_await {
                    format!("await {call}")
                } else {
                    call
                })
            }
            "haptics/impact" => {
                let arg0 = args.first().ok_or_else(|| {
                    CompileError::Internal("haptics/impact requires 1 argument".to_string())
                })?;
                let arg_code = emit_expr(arg0, env, Some(&ValueType::String), true, ctx)?;
                Ok(format!("RefinelHaptics.impact({arg_code})"))
            }
            "biometrics/authenticate" => {
                let arg0 = args.first().ok_or_else(|| {
                    CompileError::Internal(
                        "biometrics/authenticate requires 1 argument".to_string(),
                    )
                })?;
                let arg_code = emit_expr(arg0, env, Some(&ValueType::String), true, ctx)?;
                let call = format!("RefinelBiometrics.authenticate({arg_code})");
                Ok(if ctx.auto_await {
                    format!("await {call}")
                } else {
                    call
                })
            }
            "http/get" => {
                if args.is_empty() || args.len() > 2 {
                    return Err(CompileError::Internal(
                        "http/get expects a URL and optional headers".to_string(),
                    ));
                }
                let arg0 = args.first().ok_or_else(|| {
                    CompileError::Internal("http/get requires 1 argument".to_string())
                })?;
                let url_code = emit_expr(arg0, env, Some(&ValueType::String), true, ctx)?;
                let call = if let Some(headers) = args.get(1) {
                    let headers_code = emit_expr(
                        headers,
                        env,
                        Some(&ValueType::List(Box::new(ValueType::Named(
                            "HttpHeader".to_string(),
                        )))),
                        true,
                        ctx,
                    )?;
                    format!("RefinelHttp.get({url_code}, headers: {headers_code})")
                } else {
                    format!("RefinelHttp.get({url_code})")
                };
                Ok(if ctx.auto_await {
                    format!("await {call}")
                } else {
                    call
                })
            }
            "http/post" => {
                if args.len() < 2 || args.len() > 3 {
                    return Err(CompileError::Internal(
                        "http/post expects a URL, a body, and optional headers".to_string(),
                    ));
                }
                let (Some(url), Some(body)) = (args.first(), args.get(1)) else {
                    return Err(CompileError::Internal(
                        "http/post requires 2 arguments".to_string(),
                    ));
                };
                let url_code = emit_expr(url, env, Some(&ValueType::String), true, ctx)?;
                let body_code = emit_expr(body, env, Some(&ValueType::String), true, ctx)?;
                let call = if let Some(headers) = args.get(2) {
                    let headers_code = emit_expr(
                        headers,
                        env,
                        Some(&ValueType::List(Box::new(ValueType::Named(
                            "HttpHeader".to_string(),
                        )))),
                        true,
                        ctx,
                    )?;
                    format!("RefinelHttp.post({url_code}, {body_code}, headers: {headers_code})")
                } else {
                    format!("RefinelHttp.post({url_code}, {body_code})")
                };
                Ok(if ctx.auto_await {
                    format!("await {call}")
                } else {
                    call
                })
            }
            "http/post-json" => {
                if args.len() < 2 || args.len() > 3 {
                    return Err(CompileError::Internal(
                        "http/post-json expects a URL, a JSON body, and optional headers"
                            .to_string(),
                    ));
                }
                let (Some(url), Some(body)) = (args.first(), args.get(1)) else {
                    return Err(CompileError::Internal(
                        "http/post-json requires 2 arguments".to_string(),
                    ));
                };
                let url_code = emit_expr(url, env, Some(&ValueType::String), true, ctx)?;
                let body_code = emit_expr(body, env, Some(&ValueType::String), true, ctx)?;
                let call = if let Some(headers) = args.get(2) {
                    let headers_code = emit_expr(
                        headers,
                        env,
                        Some(&ValueType::List(Box::new(ValueType::Named(
                            "HttpHeader".to_string(),
                        )))),
                        true,
                        ctx,
                    )?;
                    format!(
                        "RefinelHttp.postJson({url_code}, {body_code}, headers: {headers_code})"
                    )
                } else {
                    format!("RefinelHttp.postJson({url_code}, {body_code})")
                };
                Ok(if ctx.auto_await {
                    format!("await {call}")
                } else {
                    call
                })
            }
            other => Err(CompileError::Internal(format!(
                "unsupported capability '{other}' on target 'swiftui'"
            ))),
        },
        Expr::Call { name, args, .. } => {
            if is_builtin_pure_fn(name) {
                emit_builtin_swift(name, args, env, expected, ctx)
            } else if let Some((scope, f_decl)) = ctx.app.resolve_function(ctx.screen, name) {
                let mut call_args = Vec::with_capacity(args.len());
                for (arg, param) in args.iter().zip(f_decl.params.iter()) {
                    call_args.push(emit_expr_coerced(arg, env, Some(&param.ty), ctx)?);
                }
                let callee = swift_fn_ref(scope, &f_decl.name, ctx.screen.is_some());
                Ok(format!("{callee}({})", call_args.join(", ")))
            } else {
                Err(CompileError::Internal(format!(
                    "unknown function '{name}' cannot be compiled"
                )))
            }
        }
    }
}

fn swift_fn_ref(scope: FunctionScope, name: &str, in_screen: bool) -> String {
    let ident = swift_ident(name);
    match scope {
        FunctionScope::App => {
            if in_screen {
                format!("RefinelLogic.{ident}")
            } else {
                ident
            }
        }
        FunctionScope::Screen => format!("Self.{ident}"),
    }
}

fn emit_swift_unary_cb(
    cb: &Expr,
    param_ty: Option<&ValueType>,
    expected_ret: Option<&ValueType>,
    env: &HashMap<&str, ValueType>,
    ctx: &EmitCtx<'_>,
) -> Result<String, CompileError> {
    let pure_ctx = EmitCtx {
        auto_await: false,
        ..*ctx
    };
    match cb {
        Expr::Lambda { params, body, .. } => {
            let p = &params[0];
            let eff_ty = p.ty.as_ref().or(param_ty).cloned();
            let mut body_env = env.clone();
            if let Some(t) = &eff_ty {
                body_env.insert(p.name.as_str(), t.clone());
            }
            let body_code = emit_expr_coerced(body, &body_env, expected_ret, &pure_ctx)?;
            let p_ident = swift_ident(&p.name);
            let p_sig = match eff_ty {
                Some(t) => format!("({p_ident}: {})", swift_type(&t)),
                None => p_ident,
            };
            Ok(format!("{{ {p_sig} in {body_code} }}"))
        }
        Expr::Var(fn_name, _) => {
            let Some((scope, f_decl)) = ctx.app.resolve_function(ctx.screen, fn_name) else {
                return Err(CompileError::Internal(format!(
                    "unknown pure function callback '{fn_name}'"
                )));
            };
            let callee = swift_fn_ref(scope, &f_decl.name, ctx.screen.is_some());
            Ok(format!("{{ {callee}($0) }}"))
        }
        _ => Err(CompileError::Internal(
            "expected lambda or pure function callback".to_string(),
        )),
    }
}

fn emit_swift_binary_cb(
    cb: &Expr,
    p1_ty: Option<&ValueType>,
    p2_ty: Option<&ValueType>,
    expected_ret: Option<&ValueType>,
    env: &HashMap<&str, ValueType>,
    ctx: &EmitCtx<'_>,
) -> Result<String, CompileError> {
    let pure_ctx = EmitCtx {
        auto_await: false,
        ..*ctx
    };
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
            let body_code = emit_expr_coerced(body, &body_env, expected_ret, &pure_ctx)?;
            Ok(format!(
                "{{ {}, {} in {body_code} }}",
                swift_ident(&p1.name),
                swift_ident(&p2.name)
            ))
        }
        Expr::Var(fn_name, _) => {
            let Some((scope, f_decl)) = ctx.app.resolve_function(ctx.screen, fn_name) else {
                return Err(CompileError::Internal(format!(
                    "unknown pure function callback '{fn_name}'"
                )));
            };
            let callee = swift_fn_ref(scope, &f_decl.name, ctx.screen.is_some());
            Ok(format!("{{ {callee}($0, $1) }}"))
        }
        _ => Err(CompileError::Internal(
            "expected binary lambda or pure function callback".to_string(),
        )),
    }
}

fn emit_builtin_swift(
    name: &str,
    args: &[Expr],
    env: &HashMap<&str, ValueType>,
    expected: Option<&ValueType>,
    ctx: &EmitCtx<'_>,
) -> Result<String, CompileError> {
    match name {
        "abs" => {
            let a = emit_expr(&args[0], env, expected, true, ctx)?;
            Ok(format!("Swift.abs({a})"))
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
            Ok(format!("Swift.{name}({a}, {b})"))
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
            let a = emit_expr(&args[0], env, None, true, ctx)?;
            Ok(format!("Double({a})"))
        }
        "to-int" => {
            let a = emit_expr(&args[0], env, None, true, ctx)?;
            Ok(format!("Int({a})"))
        }
        "trim" => {
            let s = emit_expr(&args[0], env, Some(&ValueType::String), false, ctx)?;
            Ok(format!(
                "{s}.trimmingCharacters(in: .whitespacesAndNewlines)"
            ))
        }
        "lower" => {
            let s = emit_expr(&args[0], env, Some(&ValueType::String), false, ctx)?;
            Ok(format!("{s}.lowercased()"))
        }
        "upper" => {
            let s = emit_expr(&args[0], env, Some(&ValueType::String), false, ctx)?;
            Ok(format!("{s}.uppercased()"))
        }
        "starts-with?" => {
            let s = emit_expr(&args[0], env, Some(&ValueType::String), false, ctx)?;
            let p = emit_expr(&args[1], env, Some(&ValueType::String), true, ctx)?;
            Ok(format!("{s}.hasPrefix({p})"))
        }
        "ends-with?" => {
            let s = emit_expr(&args[0], env, Some(&ValueType::String), false, ctx)?;
            let p = emit_expr(&args[1], env, Some(&ValueType::String), true, ctx)?;
            Ok(format!("{s}.hasSuffix({p})"))
        }
        "contains?" => {
            let coll_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            if coll_ty == Some(ValueType::String) {
                let s = emit_expr(&args[0], env, Some(&ValueType::String), true, ctx)?;
                let sub = emit_expr(&args[1], env, Some(&ValueType::String), true, ctx)?;
                Ok(format!("RefinelRuntime.strContains({s}, {sub})"))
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
            Ok(format!("{s}.replacingOccurrences(of: {from}, with: {to})"))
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
            Ok(format!("{xs}.joined(separator: {sep})"))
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
            let a = emit_expr(&args[0], env, None, false, ctx)?;
            Ok(format!("{a}.count"))
        }
        "empty?" => {
            let a = emit_expr(&args[0], env, None, false, ctx)?;
            Ok(format!("{a}.isEmpty"))
        }
        "first" => {
            let exp_list = match expected {
                Some(ValueType::Option(t)) => Some(ValueType::List(t.clone())),
                _ => None,
            };
            let xs = emit_expr(&args[0], env, exp_list.as_ref(), false, ctx)?;
            Ok(format!("{xs}.first"))
        }
        "last" => {
            let exp_list = match expected {
                Some(ValueType::Option(t)) => Some(ValueType::List(t.clone())),
                _ => None,
            };
            let xs = emit_expr(&args[0], env, exp_list.as_ref(), false, ctx)?;
            Ok(format!("{xs}.last"))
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
            Ok(format!("Array({xs}.reversed())"))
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
            let cb = emit_swift_unary_cb(&args[1], elem_ty, out_elem, env, ctx)?;
            Ok(format!("{xs}.map({cb})"))
        }
        "filter" => {
            let list_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, expected);
            let elem_ty = match list_ty.as_ref().or(expected) {
                Some(ValueType::List(t)) => Some(t.as_ref()),
                _ => None,
            };
            let xs = emit_expr(&args[0], env, list_ty.as_ref().or(expected), false, ctx)?;
            let cb = emit_swift_unary_cb(&args[1], elem_ty, Some(&ValueType::Bool), env, ctx)?;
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
                false,
                ctx,
            )?;
            let cb = emit_swift_unary_cb(&args[1], elem_ty, Some(&ValueType::Bool), env, ctx)?;
            Ok(format!("{xs}.first(where: {cb})"))
        }
        "any?" => {
            let list_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            let elem_ty = match &list_ty {
                Some(ValueType::List(t)) => Some(t.as_ref()),
                _ => None,
            };
            let xs = emit_expr(&args[0], env, list_ty.as_ref(), false, ctx)?;
            let cb = emit_swift_unary_cb(&args[1], elem_ty, Some(&ValueType::Bool), env, ctx)?;
            Ok(format!("{xs}.contains(where: {cb})"))
        }
        "all?" => {
            let list_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            let elem_ty = match &list_ty {
                Some(ValueType::List(t)) => Some(t.as_ref()),
                _ => None,
            };
            let xs = emit_expr(&args[0], env, list_ty.as_ref(), false, ctx)?;
            let cb = emit_swift_unary_cb(&args[1], elem_ty, Some(&ValueType::Bool), env, ctx)?;
            Ok(format!("{xs}.allSatisfy({cb})"))
        }
        "sort-by" | "sort-by-desc" => {
            let list_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, expected);
            let elem_ty = match list_ty.as_ref().or(expected) {
                Some(ValueType::List(t)) => Some(t.as_ref()),
                _ => None,
            };
            let xs = emit_expr(&args[0], env, list_ty.as_ref().or(expected), true, ctx)?;
            let cb = emit_swift_unary_cb(&args[1], elem_ty, None, env, ctx)?;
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
            let cb = emit_swift_binary_cb(&args[2], acc_ty, elem_ty, acc_ty, env, ctx)?;
            Ok(format!("{xs}.reduce({init}, {cb})"))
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
            Ok(format!("({o} != nil)"))
        }
        "is-none" => {
            let o = emit_expr(&args[0], env, None, false, ctx)?;
            Ok(format!("({o} == nil)"))
        }
        "unwrap-or" => {
            let src_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            match &src_ty {
                Some(ValueType::Result { ok, .. }) => {
                    let r = emit_expr(&args[0], env, src_ty.as_ref(), false, ctx)?;
                    let def = emit_expr_coerced(&args[1], env, Some(ok.as_ref()), ctx)?;
                    Ok(format!("{r}.unwrapOr({def})"))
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
            let r = emit_expr(&args[0], env, src_ty.as_ref(), false, ctx)?;
            let cb = emit_swift_unary_cb(&args[1], ok_ty, exp_ok, env, ctx)?;
            Ok(format!("{r}.mapOk({cb})"))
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
            let r = emit_expr(&args[0], env, src_ty.as_ref(), false, ctx)?;
            let cb = emit_swift_unary_cb(&args[1], err_ty, exp_err, env, ctx)?;
            Ok(format!("{r}.mapErr({cb})"))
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
            let cb = emit_swift_unary_cb(&args[1], inner_ty, exp_inner, env, ctx)?;
            Ok(format!("RefinelRuntime.optionMap({o}, {cb})"))
        }
        "and-then" => {
            let src_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            match &src_ty {
                Some(ValueType::Result { ok, .. }) => {
                    let r = emit_expr(&args[0], env, src_ty.as_ref(), false, ctx)?;
                    let cb = emit_swift_unary_cb(&args[1], Some(ok.as_ref()), expected, env, ctx)?;
                    Ok(format!("{r}.andThen({cb})"))
                }
                _ => {
                    let inner_ty = match &src_ty {
                        Some(ValueType::Option(t)) => Some(t.as_ref()),
                        _ => None,
                    };
                    let o = emit_expr(&args[0], env, src_ty.as_ref(), true, ctx)?;
                    let cb = emit_swift_unary_cb(&args[1], inner_ty, expected, env, ctx)?;
                    Ok(format!("RefinelRuntime.optionAndThen({o}, {cb})"))
                }
            }
        }
        other => Err(CompileError::Internal(format!(
            "unsupported pure built-in '{other}' in swiftui target"
        ))),
    }
}

fn capability_is_async(capability: &str) -> bool {
    matches!(
        capability,
        "clipboard/copy" | "biometrics/authenticate" | "http/get" | "http/post" | "http/post-json"
    )
}

fn prop_keyword<'a>(node: &'a ViewNode, prop_name: &str) -> Option<&'a str> {
    node.prop(prop_name).and_then(|p| match &p.value {
        PropValue::Literal(LiteralValue::Keyword(kw)) => Some(kw.as_str()),
        _ => None,
    })
}

fn prop_icon(node: &ViewNode) -> Option<&str> {
    node.prop("icon").and_then(|p| match &p.value {
        PropValue::IconRef { name, .. } => Some(name.as_str()),
        _ => None,
    })
}

fn swift_known_sf_symbol(icon_name: &str) -> Option<&'static str> {
    match icon_name {
        "copy" => Some("doc.on.doc"),
        "plus" => Some("plus"),
        "check" => Some("checkmark"),
        "trash" => Some("trash"),
        "edit" => Some("pencil"),
        "search" => Some("magnifyingglass"),
        "settings" => Some("gearshape"),
        "close" => Some("xmark"),
        "arrow-right" => Some("arrow.right"),
        "sparkles" => Some("sparkles"),
        "refresh" => Some("arrow.clockwise"),
        "share" => Some("square.and.arrow.up"),
        "heart" => Some("heart"),
        "star" => Some("star"),
        "info" => Some("info.circle"),
        _ => None,
    }
}

fn swift_icon_expr(icon_name: &str, size_expr: &str) -> String {
    if let Some(sf) = swift_known_sf_symbol(icon_name) {
        return format!(
            "Image(systemName: {}).font(.system(size: {size_expr}))",
            swift_string_literal(sf)
        );
    }
    let canonical = refinel_core::canonical_icon_name(icon_name).unwrap_or(icon_name);
    if let Some(entry) = refinel_core::lookup_icon(canonical) {
        let mut path_cmds = String::new();
        for shape in &entry.paths {
            let cmds = refinel_core::expand_icon_path(&shape.d);
            for cmd in cmds {
                match cmd[0] as u8 as char {
                    'M' => {
                        path_cmds.push_str(&format!(
                            "p.move(to: CGPoint(x: {}, y: {}))\n",
                            cmd[1], cmd[2]
                        ));
                    }
                    'L' => {
                        path_cmds.push_str(&format!(
                            "p.addLine(to: CGPoint(x: {}, y: {}))\n",
                            cmd[1], cmd[2]
                        ));
                    }
                    'C' => {
                        path_cmds.push_str(&format!(
                            "p.addCurve(to: CGPoint(x: {}, y: {}), control1: CGPoint(x: {}, y: {}), control2: CGPoint(x: {}, y: {}))\n",
                            cmd[5], cmd[6], cmd[1], cmd[2], cmd[3], cmd[4]
                        ));
                    }
                    'Z' => path_cmds.push_str("p.closeSubpath()\n"),
                    _ => {}
                }
            }
        }
        return format!(
            "RefinelVectorIcon(name: {}, size: {size_expr}, draw: {{ p in\n{path_cmds}}})",
            swift_string_literal(canonical)
        );
    }
    "Image(systemName: \"questionmark.circle\").font(.system(size: 16))".to_string()
}

fn swift_type(ty: &ValueType) -> String {
    match ty {
        ValueType::Int => "Int".to_string(),
        ValueType::Float => "Double".to_string(),
        ValueType::Bool => "Bool".to_string(),
        ValueType::String => "String".to_string(),
        ValueType::Unit => "Void".to_string(),
        ValueType::List(inner) => format!("[{}]", swift_type(inner)),
        ValueType::Option(inner) => format!("Optional<{}>", swift_type(inner)),
        ValueType::Result { ok, err } => {
            format!("RefinelResult<{}, {}>", swift_type(ok), swift_type(err))
        }
        ValueType::Named(name) => swift_type_ident(name),
    }
}

fn swift_type_ident(raw: &str) -> String {
    let p = pascal_case(raw);
    if p.is_empty() {
        "RefinelType".to_string()
    } else {
        p
    }
}

fn swift_shadows_type(app: &App, name: &str) -> bool {
    pascal_case(&app.name) == name
        || app
            .records
            .iter()
            .any(|r| swift_type_ident(&r.name) == name)
        || app.enums.iter().any(|e| swift_type_ident(&e.name) == name)
}

fn swift_shadows_concurrency_task(app: &App) -> bool {
    swift_shadows_type(app, "Task")
}

fn swift_font_weight(kw: &str) -> &'static str {
    match kw {
        "ultra-light" => ".ultraLight",
        "thin" => ".thin",
        "light" => ".light",
        "regular" => ".regular",
        "medium" => ".medium",
        "semibold" => ".semibold",
        "bold" => ".bold",
        "heavy" => ".heavy",
        "black" => ".black",
        _ => ".regular",
    }
}

fn emit_font_expr(node: &ViewNode, size: &str, default_weight: &str) -> String {
    let weight = swift_font_weight(prop_keyword(node, "weight").unwrap_or(default_weight));
    match node.prop("font").map(|p| &p.value) {
        Some(PropValue::Literal(LiteralValue::Str(custom_name))) => {
            format!(
                "Font.custom({}, size: {size}).weight({weight})",
                swift_string_literal(custom_name)
            )
        }
        Some(PropValue::Literal(LiteralValue::Keyword(kw))) => {
            let design = swift_font_design(kw);
            format!(".system(size: {size}, weight: {weight}, design: {design})")
        }
        _ => {
            format!(".system(size: {size}, weight: {weight}, design: .default)")
        }
    }
}

fn swift_font_design(kw: &str) -> &'static str {
    match kw {
        "rounded" => ".rounded",
        "monospaced" | "mono" => ".monospaced",
        "serif" => ".serif",
        "system" | "default" => ".default",
        _ => ".default",
    }
}

fn format_swift_float(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{:.1}", value)
    } else {
        format_number(value)
    }
}

fn swift_string_literal(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    push_swift_escaped(&mut out, s);
    out.push('"');
    out
}

fn push_swift_escaped(out: &mut String, s: &str) {
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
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

fn screen_view_name(name: &str) -> Result<String, CompileError> {
    let pascal = pascal_case(name);
    if pascal.is_empty() {
        return Err(CompileError::Internal(format!(
            "invalid screen identifier '{name}'"
        )));
    }
    if pascal.ends_with("View") {
        Ok(pascal)
    } else {
        Ok(format!("{pascal}View"))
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

fn swift_ident(raw: &str) -> String {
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
    if is_swift_keyword(&out) {
        format!("`{out}`")
    } else {
        out
    }
}

fn is_swift_keyword(ident: &str) -> bool {
    matches!(
        ident,
        "associatedtype"
            | "class"
            | "deinit"
            | "enum"
            | "extension"
            | "fileprivate"
            | "func"
            | "import"
            | "init"
            | "inout"
            | "internal"
            | "let"
            | "open"
            | "operator"
            | "private"
            | "precedencegroup"
            | "protocol"
            | "public"
            | "rethrows"
            | "static"
            | "struct"
            | "subscript"
            | "typealias"
            | "var"
            | "break"
            | "case"
            | "catch"
            | "continue"
            | "default"
            | "defer"
            | "do"
            | "else"
            | "fallthrough"
            | "for"
            | "guard"
            | "if"
            | "in"
            | "repeat"
            | "return"
            | "throw"
            | "switch"
            | "where"
            | "while"
            | "as"
            | "false"
            | "is"
            | "nil"
            | "self"
            | "Self"
            | "super"
            | "throws"
            | "true"
            | "try"
    )
}
