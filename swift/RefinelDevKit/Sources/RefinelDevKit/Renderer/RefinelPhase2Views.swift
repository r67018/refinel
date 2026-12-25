import SwiftUI

#if canImport(UIKit)
import UIKit
#endif

// MARK: - Flex Stack Layout (M7)

struct RefinelFlexKey: LayoutValueKey {
    static let defaultValue: CGFloat = 0
}

/// Exact Compose-matching weighted stack layout (`fill = true`) for `:flex` children.
public struct RefinelFlexStackLayout: Layout {
    public let axis: Axis
    public let spacing: CGFloat
    public let horizontalAlignment: HorizontalAlignment
    public let verticalAlignment: VerticalAlignment

    public init(
        axis: Axis,
        spacing: CGFloat = 0,
        horizontalAlignment: HorizontalAlignment = .leading,
        verticalAlignment: VerticalAlignment = .center
    ) {
        self.axis = axis
        self.spacing = spacing
        self.horizontalAlignment = horizontalAlignment
        self.verticalAlignment = verticalAlignment
    }

    private func mainSize(_ size: CGSize) -> CGFloat {
        axis == .horizontal ? size.width : size.height
    }

    private func crossSize(_ size: CGSize) -> CGFloat {
        axis == .horizontal ? size.height : size.width
    }

    private func makeSize(main: CGFloat, cross: CGFloat) -> CGSize {
        axis == .horizontal
            ? CGSize(width: main, height: cross)
            : CGSize(width: cross, height: main)
    }

    private func makeProposal(main: CGFloat?, cross: CGFloat?) -> ProposedViewSize {
        axis == .horizontal
            ? ProposedViewSize(width: main, height: cross)
            : ProposedViewSize(width: cross, height: main)
    }

    public func sizeThatFits(
        proposal: ProposedViewSize,
        subviews: Subviews,
        cache: inout ()
    ) -> CGSize {
        guard !subviews.isEmpty else { return .zero }
        let totalSpacing = spacing * CGFloat(max(0, subviews.count - 1))
        let availMain = axis == .horizontal ? proposal.width : proposal.height
        let crossProposal = axis == .horizontal ? proposal.height : proposal.width

        // Unbounded fallback when main-axis proposal is nil or infinite.
        guard let availMain, availMain.isFinite else {
            var mainTotal: CGFloat = 0
            var maxCross: CGFloat = 0
            let childProposal = makeProposal(main: nil, cross: crossProposal)
            for subview in subviews {
                let measured = subview.sizeThatFits(childProposal)
                mainTotal += mainSize(measured)
                maxCross = max(maxCross, crossSize(measured))
            }
            return makeSize(main: mainTotal + totalSpacing, cross: maxCross)
        }

        // Pass 1: measure non-flex children sequentially with remaining main-axis budget.
        var usedMain: CGFloat = 0
        var maxCross: CGFloat = 0
        var totalWeight: CGFloat = 0
        for subview in subviews {
            let weight = subview[RefinelFlexKey.self]
            if weight > 0 {
                totalWeight += weight
            } else {
                let rem = max(0, availMain - totalSpacing - usedMain)
                let measured = subview.sizeThatFits(makeProposal(main: rem, cross: crossProposal))
                usedMain += mainSize(measured)
                maxCross = max(maxCross, crossSize(measured))
            }
        }

        // Pass 2: distribute remaining space proportionally to flex children (`fill = true`).
        if totalWeight > 0 {
            let remaining = max(0, availMain - totalSpacing - usedMain)
            for subview in subviews {
                let weight = subview[RefinelFlexKey.self]
                guard weight > 0 else { continue }
                let share = remaining * (weight / totalWeight)
                let measured = subview.sizeThatFits(makeProposal(main: share, cross: crossProposal))
                maxCross = max(maxCross, crossSize(measured))
            }
            return makeSize(main: usedMain + totalSpacing + remaining, cross: maxCross)
        }

        return makeSize(main: usedMain + totalSpacing, cross: maxCross)
    }

    public func placeSubviews(
        in bounds: CGRect,
        proposal: ProposedViewSize,
        subviews: Subviews,
        cache: inout ()
    ) {
        guard !subviews.isEmpty else { return }
        let totalSpacing = spacing * CGFloat(max(0, subviews.count - 1))
        let availMain = axis == .horizontal ? bounds.width : bounds.height
        let crossProposal = axis == .horizontal ? bounds.height : bounds.width

        var mainSizes = Array(repeating: CGFloat(0), count: subviews.count)
        var crossSizes = Array(repeating: CGFloat(0), count: subviews.count)
        var usedMain: CGFloat = 0
        var totalWeight: CGFloat = 0

        for (idx, subview) in subviews.enumerated() {
            let weight = subview[RefinelFlexKey.self]
            if weight > 0 {
                totalWeight += weight
            } else {
                let rem = max(0, availMain - totalSpacing - usedMain)
                let measured = subview.sizeThatFits(makeProposal(main: rem, cross: crossProposal))
                let m = mainSize(measured)
                let c = crossSize(measured)
                mainSizes[idx] = m
                crossSizes[idx] = c
                usedMain += m
            }
        }

        if totalWeight > 0 {
            let remaining = max(0, availMain - totalSpacing - usedMain)
            for (idx, subview) in subviews.enumerated() {
                let weight = subview[RefinelFlexKey.self]
                guard weight > 0 else { continue }
                let share = remaining * (weight / totalWeight)
                let measured = subview.sizeThatFits(makeProposal(main: share, cross: crossProposal))
                mainSizes[idx] = share
                crossSizes[idx] = crossSize(measured)
            }
        }

        var cursor = axis == .horizontal ? bounds.minX : bounds.minY
        for (idx, subview) in subviews.enumerated() {
            let m = mainSizes[idx]
            let c = crossSizes[idx]
            let origin: CGPoint
            if axis == .horizontal {
                let y: CGFloat
                switch verticalAlignment {
                case .top:
                    y = bounds.minY
                case .bottom:
                    y = bounds.maxY - c
                default:
                    y = bounds.minY + (bounds.height - c) / 2.0
                }
                origin = CGPoint(x: cursor, y: y)
            } else {
                let x: CGFloat
                switch horizontalAlignment {
                case .leading:
                    x = bounds.minX
                case .trailing:
                    x = bounds.maxX - c
                default:
                    x = bounds.minX + (bounds.width - c) / 2.0
                }
                origin = CGPoint(x: x, y: cursor)
            }
            subview.place(
                at: origin,
                anchor: .topLeading,
                proposal: makeProposal(main: m, cross: c)
            )
            cursor += m + spacing
        }
    }
}

// MARK: - Radial Gradient & Background View (M8)

struct RefinelRadialGradientView: View {
    let stops: [Gradient.Stop]

    var body: some View {
        GeometryReader { proxy in
            let endRadius = RefinelRendererHelpers.radialGradientEndRadius(
                width: proxy.size.width,
                height: proxy.size.height
            )
            RadialGradient(
                gradient: Gradient(stops: stops),
                center: .center,
                startRadius: 0,
                endRadius: max(endRadius, 0.001)
            )
        }
    }
}

struct RefinelBackgroundView: View {
    let value: ResolvedPropValue?
    let defaultColor: Color
    let colorScheme: ColorScheme

    var body: some View {
        switch value {
        case .radialGradient(let stops) where stops.count >= 2:
            RefinelRadialGradientView(
                stops: RefinelRendererHelpers.resolvedGradientStops(stops, colorScheme: colorScheme)
            )
        case .linearGradient(let angle, let stops) where stops.count >= 2:
            let rad = angle * .pi / 180.0
            let dx = sin(rad)
            let dy = -cos(rad)
            let start = UnitPoint(x: min(max(0.5 - 0.5 * dx, 0), 1), y: min(max(0.5 - 0.5 * dy, 0), 1))
            let end = UnitPoint(x: min(max(0.5 + 0.5 * dx, 0), 1), y: min(max(0.5 + 0.5 * dy, 0), 1))
            LinearGradient(
                stops: RefinelRendererHelpers.resolvedGradientStops(stops, colorScheme: colorScheme),
                startPoint: start,
                endPoint: end
            )
        case .color(let light, let dark):
            Color(refinelHex: colorScheme == .dark ? dark : light) ?? defaultColor
        case .string(let hex):
            Color(refinelHex: hex) ?? defaultColor
        default:
            defaultColor
        }
    }
}

// MARK: - Border Style, Structured Shadow, Layout Direction & Keyboard Type

public enum RefinelBorderStyle: String, Sendable, Equatable {
    case solid
    case dashed
    case dotted
}

public enum RefinelKeyboardTypeKind: String, Sendable, Equatable {
    case `default`
    case email
    case number
    case decimal
    case phone
    case url
}

// MARK: - Vector Icons, Text Transform, Safe Area & Transitions

public struct RefinelIconData: Sendable, Equatable {
    public let name: String
    public let shapes: [ResolvedIconShape]

    public init(name: String, shapes: [ResolvedIconShape] = []) {
        self.name = name
        self.shapes = shapes
    }
}

public enum RefinelSVGPathParser {
    /// Parses an expanded SVG path string containing absolute `M`, `L`, `C`, and `Z` commands.
    public static func parse(_ d: String) -> Path {
        var path = Path()
        let tokens = d.split(whereSeparator: { $0.isWhitespace || $0 == "," }).map(String.init)
        var i = 0
        while i < tokens.count {
            let cmd = tokens[i]
            switch cmd {
            case "M":
                guard i + 2 < tokens.count,
                      let x = Double(tokens[i + 1]),
                      let y = Double(tokens[i + 2]) else {
                    return path
                }
                path.move(to: CGPoint(x: x, y: y))
                i += 3
            case "L":
                guard i + 2 < tokens.count,
                      let x = Double(tokens[i + 1]),
                      let y = Double(tokens[i + 2]) else {
                    return path
                }
                path.addLine(to: CGPoint(x: x, y: y))
                i += 3
            case "C":
                guard i + 6 < tokens.count,
                      let x1 = Double(tokens[i + 1]),
                      let y1 = Double(tokens[i + 2]),
                      let x2 = Double(tokens[i + 3]),
                      let y2 = Double(tokens[i + 4]),
                      let x = Double(tokens[i + 5]),
                      let y = Double(tokens[i + 6]) else {
                    return path
                }
                path.addCurve(
                    to: CGPoint(x: x, y: y),
                    control1: CGPoint(x: x1, y: y1),
                    control2: CGPoint(x: x2, y: y2)
                )
                i += 7
            case "Z", "z":
                path.closeSubpath()
                i += 1
            default:
                i += 1
            }
        }
        return path
    }
}

public struct RefinelVectorIcon: View {
    public let name: String
    public let shapes: [ResolvedIconShape]
    public let size: CGFloat
    public let color: Color

    public init(
        name: String,
        shapes: [ResolvedIconShape] = [],
        size: CGFloat = 24,
        color: Color = .primary
    ) {
        self.name = name
        self.shapes = shapes
        self.size = size
        self.color = color
    }

    public init(icon: RefinelIconData, size: CGFloat = 24, color: Color = .primary) {
        self.init(name: icon.name, shapes: icon.shapes, size: size, color: color)
    }

    public var body: some View {
        if !shapes.isEmpty {
            Canvas { context, canvasSize in
                let scale = min(canvasSize.width, canvasSize.height) / 24.0
                let transform = CGAffineTransform(scaleX: scale, y: scale)
                let strokeStyle = StrokeStyle(
                    lineWidth: max(1.0, 2.0 * scale),
                    lineCap: .round,
                    lineJoin: .round
                )
                for shape in shapes {
                    let parsed = RefinelSVGPathParser.parse(shape.d)
                    let scaled = parsed.applying(transform)
                    if shape.filled {
                        context.fill(scaled, with: .color(color))
                    } else {
                        context.stroke(scaled, with: .color(color), style: strokeStyle)
                    }
                }
            }
            .frame(width: size, height: size)
        } else {
            Image(systemName: RefinelIcons.sfSymbolName(for: name))
                .font(.system(size: size))
                .foregroundStyle(color)
        }
    }
}

/// Applies `:text-transform` (`:none`, `:uppercase`, `:lowercase`, `:capitalize`)
/// with the exact word-boundary rules shared with `refinel_core::apply_text_transform`.
public func refinelApplyTextTransform(_ text: String, _ mode: String) -> String {
    let trimmed = mode.trimmingCharacters(in: .whitespacesAndNewlines)
    let normalized = (trimmed.hasPrefix(":") ? String(trimmed.dropFirst()) : trimmed).lowercased()
    switch normalized {
    case "uppercase":
        return text.uppercased()
    case "lowercase":
        return text.lowercased()
    case "capitalize":
        var out = ""
        out.reserveCapacity(text.count)
        var capitalizeNext = true
        let letters = CharacterSet.letters
        let alphanumerics = CharacterSet.alphanumerics
        for scalar in text.unicodeScalars {
            if capitalizeNext && letters.contains(scalar) {
                out.append(String(scalar).uppercased())
                capitalizeNext = false
            } else {
                out.unicodeScalars.append(scalar)
                capitalizeNext = !alphanumerics.contains(scalar) && scalar != "'"
            }
        }
        return out
    default:
        return text
    }
}

struct RefinelIgnoresSafeAreaModifier: ViewModifier {
    let edges: Edge.Set?

    @ViewBuilder
    func body(content: Content) -> some View {
        if let edges {
            content.ignoresSafeArea(.all, edges: edges)
        } else {
            content
        }
    }
}

private let refinelAnimatablePropKeys: [String] = [
    "bg", "color", "size", "padding", "padding-x", "padding-y",
    "padding-top", "padding-right", "padding-bottom", "padding-left",
    "margin", "margin-x", "margin-y",
    "margin-top", "margin-right", "margin-bottom", "margin-left",
    "width", "height", "min-width", "max-width", "min-height", "max-height",
    "radius", "radius-top", "radius-bottom",
    "radius-top-left", "radius-top-right", "radius-bottom-right", "radius-bottom-left",
    "border", "border-top", "border-right", "border-bottom", "border-left", "border-color",
    "shadow", "shadow-color", "shadow-x", "shadow-y", "shadow-blur", "shadow-spread",
    "backdrop-blur", "blur", "opacity", "scale", "rotate", "offset-x", "offset-y", "clip",
    "line-height", "letter-spacing"
]

struct RefinelTransitionModifier: ViewModifier {
    let props: [String: ResolvedPropValue]

    private var signature: [String: ResolvedPropValue] {
        var result: [String: ResolvedPropValue] = [:]
        for key in refinelAnimatablePropKeys {
            if let value = props[key] {
                result[key] = value
            }
        }
        return result
    }

    @ViewBuilder
    func body(content: Content) -> some View {
        if let animation = RefinelRendererHelpers.resolveTransitionAnimation(props: props) {
            content.animation(animation, value: signature)
        } else {
            content
        }
    }
}

struct RefinelShadowModifier: ViewModifier {
    let props: [String: ResolvedPropValue]
    let colorScheme: ColorScheme
    var corners: RefinelCornerRadii = RefinelCornerRadii(
        topLeading: 0,
        topTrailing: 0,
        bottomTrailing: 0,
        bottomLeading: 0
    )

    @ViewBuilder
    func body(content: Content) -> some View {
        if RefinelRendererHelpers.hasStructuredShadow(props) {
            let color = RefinelRendererHelpers.resolvedStructuredShadowColor(
                props,
                colorScheme: colorScheme
            )
            let x = RefinelRendererHelpers.numberValue(props["shadow-x"]) ?? 0
            let y = RefinelRendererHelpers.numberValue(props["shadow-y"]) ?? 4
            let blur = max(0, RefinelRendererHelpers.numberValue(props["shadow-blur"]) ?? 12)
            let spread = RefinelRendererHelpers.numberValue(props["shadow-spread"]) ?? 0
            if abs(spread) > 0.0001 {
                content.background {
                    corners.shape
                        .fill(color)
                        .padding(-spread)
                        .blur(radius: blur)
                        .offset(x: x, y: y)
                        .allowsHitTesting(false)
                }
            } else {
                content.shadow(color: color, radius: blur, x: x, y: y)
            }
        } else if let shadowVal = RefinelRendererHelpers.numberValue(props["shadow"]), shadowVal > 0 {
            let alpha = Double(min(max(shadowVal / 100.0, 0), 1))
            content.shadow(color: Color.black.opacity(alpha), radius: 12, x: 0, y: 4)
        } else {
            content
        }
    }
}

struct RefinelLayoutDirectionModifier: ViewModifier {
    let direction: LayoutDirection?

    @ViewBuilder
    func body(content: Content) -> some View {
        if let direction {
            content.environment(\.layoutDirection, direction)
        } else {
            content
        }
    }
}

struct RefinelKeyboardTypeModifier: ViewModifier {
    let prop: ResolvedPropValue?

    @ViewBuilder
    func body(content: Content) -> some View {
        #if os(iOS)
        if prop != nil {
            content.keyboardType(RefinelRendererHelpers.resolveUIKeyboardType(prop))
        } else {
            content
        }
        #else
        content
        #endif
    }
}

// MARK: - Conditional `if` Transitions (M1, M2, m2)

struct RefinelIfTransitionEntry: Equatable {
    let id: String
    let active: Bool
    let durationSec: Double
}

struct RefinelIfTransitionAnimationsModifier: ViewModifier {
    let entries: [RefinelIfTransitionEntry]

    @ViewBuilder
    func body(content: Content) -> some View {
        if entries.isEmpty {
            content
        } else {
            applyAnimations(to: content, index: 0)
        }
    }

    private func applyAnimations<V: View>(to view: V, index: Int) -> AnyView {
        guard index < entries.count else {
            return AnyView(view)
        }
        let entry = entries[index]
        let animated = view.animation(
            .timingCurve(0.4, 0.0, 0.2, 1.0, duration: entry.durationSec),
            value: entry.active
        )
        return applyAnimations(to: animated, index: index + 1)
    }
}

// MARK: - Screen-Root Hoisted Sheet & Dialog Overlays (M3, M4, M11, B5, #55)

struct RefinelSheetOverlayHost: View {
    let root: RenderNode
    let client: RefinelDevClient
    let applyPreviewOverrides: Bool
    let onInvokeAction: ((String, [RuntimeValue]) -> Void)?
    let onSetState: ((String, RuntimeValue) -> Void)?

    var body: some View {
        let sheets = RefinelRendererHelpers.collectSheetNodes(root)
        ZStack {
            ForEach(sheets) { sheetNode in
                RefinelSheetHostItem(
                    root: root,
                    node: sheetNode,
                    client: client,
                    applyPreviewOverrides: applyPreviewOverrides,
                    onInvokeAction: onInvokeAction,
                    onSetState: onSetState
                )
            }
        }
        .frame(width: 0, height: 0)
        .allowsHitTesting(false)
    }
}

private struct RefinelSheetHostItem: View {
    let root: RenderNode
    let node: RenderNode
    let client: RefinelDevClient
    let applyPreviewOverrides: Bool
    let onInvokeAction: ((String, [RuntimeValue]) -> Void)?
    let onSetState: ((String, RuntimeValue) -> Void)?

    @Environment(\.colorScheme) private var environmentColorScheme
    @State private var dismissedForOpenCycle = false

    private var activeColorScheme: ColorScheme {
        #if os(iOS)
        return environmentColorScheme
        #else
        return client.colorSchemeOverride.preferredColorScheme ?? environmentColorScheme
        #endif
    }

    private var props: [String: ResolvedPropValue] {
        if applyPreviewOverrides {
            return client.effectiveProps(for: node)
        }
        return Dictionary(uniqueKeysWithValues: node.props.map { ($0.name, $0.value) })
    }

    private func triggerAction(_ action: String, args: [RuntimeValue]) {
        if let onInvokeAction {
            onInvokeAction(action, args)
        } else {
            client.invokeAction(action, args: args)
        }
    }

    private func triggerSetState(name: String, value: RuntimeValue) {
        if let onSetState {
            onSetState(name, value)
        } else {
            client.setState(name: name, value: value)
        }
    }

    private func dismissInteractively(
        isOpen: Bool,
        boundStateName: String?,
        onDismiss: (name: String, args: [RuntimeValue])?
    ) {
        guard isOpen, !dismissedForOpenCycle else { return }
        dismissedForOpenCycle = true
        if let name = boundStateName {
            triggerSetState(name: name, value: .bool(false))
        }
        if let onDismiss {
            triggerAction(onDismiss.name, args: onDismiss.args)
        }
    }

    var body: some View {
        let p = props
        let bound: (stateName: String, value: String)? = {
            if case .stateBind(let s, let v) = p["bind"] { return (s, v) }
            return nil
        }()
        let isOpen = bound?.value == "true"
        let onDismiss: (name: String, args: [RuntimeValue])? = {
            if case .action(let name, let args) = p["on-dismiss"] { return (name, args) }
            return nil
        }()
        let radius = RefinelRendererHelpers.numberValue(p["radius"]) ?? 16
        let sheetCorners = RefinelRendererHelpers.resolvedCornerRadii(p, defaultRadius: radius)
        let sheetBorders = RefinelRendererHelpers.resolvedEdgeBorders(p)
        let sheetBorderColor = RefinelRendererHelpers.colorValue(p["border-color"], colorScheme: activeColorScheme) ?? Color.primary
        let sheetBorderStyle = RefinelRendererHelpers.resolveBorderStyle(p["border-style"])
        let sheetMaxH = RefinelRendererHelpers.numberValue(p["max-height"])
        let sheetBackdropBlur = RefinelRendererHelpers.numberValue(p["backdrop-blur"]) ?? 0
        let sheetOpacity = RefinelRendererHelpers.resolveOpacityValue(p["opacity"])
        let gap = RefinelRendererHelpers.numberValue(p["gap"]) ?? 0
        let align = RefinelRendererHelpers.horizontalAlignment(from: RefinelRendererHelpers.keywordValue(p["align"]))
        let padInsets = RefinelRendererHelpers.resolvedPaddingEdges(p, defaultH: 20, defaultV: 20)
        let neutralBg = RefinelRendererHelpers.adaptiveNeutralSurface(for: activeColorScheme)
        let layoutDir = RefinelRendererHelpers.resolveLayoutDirection(p["layout-direction"])
        let visibleChildren = RefinelRendererHelpers.filterLayoutChildren(node.children)
        let ifEntries = RefinelRendererHelpers.collectIfTransitionEntries(
            children: visibleChildren,
            effectiveProps: { child in
                applyPreviewOverrides
                    ? client.effectiveProps(for: child)
                    : Dictionary(uniqueKeysWithValues: child.props.map { ($0.name, $0.value) })
            }
        )

        let hasOpenDialog = RefinelRendererHelpers.hasAnyOpenDialog(
            in: root,
            effectiveProps: { target in
                applyPreviewOverrides
                    ? client.effectiveProps(for: target)
                    : Dictionary(uniqueKeysWithValues: target.props.map { ($0.name, $0.value) })
            }
        )

        Color.clear
            .frame(width: 0, height: 0)
            .allowsHitTesting(false)
            .onChange(of: isOpen) { _, nowOpen in
                if nowOpen {
                    dismissedForOpenCycle = false
                }
            }
            .sheet(
                isPresented: Binding<Bool>(
                    get: { isOpen },
                    set: { next in
                        if !next {
                            dismissInteractively(
                                isOpen: isOpen,
                                boundStateName: bound?.stateName,
                                onDismiss: onDismiss
                            )
                        }
                    }
                )
            ) {
                VStack(alignment: align, spacing: gap) {
                    ForEach(visibleChildren) { child in
                        RefinelOverlayChildItem(
                            child: child,
                            client: client,
                            applyPreviewOverrides: applyPreviewOverrides,
                            onInvokeAction: onInvokeAction,
                            onSetState: onSetState
                        )
                    }
                }
                .modifier(RefinelIfTransitionAnimationsModifier(entries: ifEntries))
                .padding(padInsets.edgeInsets)
                .frame(maxHeight: sheetMaxH)
                .modifier(RefinelSheetBackdropBlurModifier(radius: sheetBackdropBlur))
                .modifier(RefinelConditionalClipFlagModifier(enabled: RefinelRendererHelpers.isClipEnabled(p), shape: sheetCorners.shape))
                .modifier(RefinelShadowModifier(props: p, colorScheme: activeColorScheme, corners: sheetCorners))
                .modifier(
                    RefinelEdgeBorderModifier(
                        borders: sheetBorders,
                        color: sheetBorderColor,
                        style: sheetBorderStyle,
                        corners: sheetCorners
                    )
                )
                .opacity(sheetOpacity ?? 1.0)
                #if os(macOS)
                .background {
                    if !hasOpenDialog {
                        Button("") {
                            dismissInteractively(
                                isOpen: isOpen,
                                boundStateName: bound?.stateName,
                                onDismiss: onDismiss
                            )
                        }
                        .keyboardShortcut(.cancelAction)
                        .frame(width: 0, height: 0)
                        .opacity(0)
                        .accessibilityHidden(true)
                    }
                }
                #endif
                .modifier(RefinelLayoutDirectionModifier(direction: layoutDir))
                .overlay {
                    RefinelDialogOverlayHost(
                        root: root,
                        client: client,
                        applyPreviewOverrides: applyPreviewOverrides,
                        onInvokeAction: onInvokeAction,
                        onSetState: onSetState,
                        suppressWhenSheetOpen: false
                    )
                }
                .presentationCornerRadius(radius)
                .presentationBackground {
                    RefinelBackgroundView(
                        value: p["bg"],
                        defaultColor: neutralBg,
                        colorScheme: activeColorScheme
                    )
                }
                #if os(iOS)
                .presentationDetents([.medium, .large])
                .presentationDragIndicator(.hidden)
                #endif
            }
    }
}

struct RefinelDialogOverlayHost: View {
    let root: RenderNode
    let client: RefinelDevClient
    let applyPreviewOverrides: Bool
    let onInvokeAction: ((String, [RuntimeValue]) -> Void)?
    let onSetState: ((String, RuntimeValue) -> Void)?
    var suppressWhenSheetOpen: Bool = true

    var body: some View {
        let dialogs = RefinelRendererHelpers.collectDialogNodes(root)
        let shouldShow = !dialogs.isEmpty && (
            !suppressWhenSheetOpen || RefinelRendererHelpers.shouldHostDialogAtRoot(
                in: root,
                effectiveProps: { target in
                    applyPreviewOverrides
                        ? client.effectiveProps(for: target)
                        : Dictionary(uniqueKeysWithValues: target.props.map { ($0.name, $0.value) })
                }
            )
        )
        if shouldShow {
            ZStack {
                ForEach(dialogs) { dialogNode in
                    RefinelDialogHostItem(
                        node: dialogNode,
                        client: client,
                        applyPreviewOverrides: applyPreviewOverrides,
                        onInvokeAction: onInvokeAction,
                        onSetState: onSetState
                    )
                }
            }
        }
    }
}

private struct RefinelDialogWidthModifier: ViewModifier {
    let width: CGFloat?
    let maxWidth: CGFloat

    @ViewBuilder
    func body(content: Content) -> some View {
        if let width {
            content.frame(width: Swift.min(width, maxWidth))
        } else {
            content.frame(maxWidth: maxWidth)
        }
    }
}

private struct RefinelDialogHostItem: View {
    let node: RenderNode
    let client: RefinelDevClient
    let applyPreviewOverrides: Bool
    let onInvokeAction: ((String, [RuntimeValue]) -> Void)?
    let onSetState: ((String, RuntimeValue) -> Void)?

    @Environment(\.colorScheme) private var environmentColorScheme
    @State private var dismissedForOpenCycle = false

    private var activeColorScheme: ColorScheme {
        #if os(iOS)
        return environmentColorScheme
        #else
        return client.colorSchemeOverride.preferredColorScheme ?? environmentColorScheme
        #endif
    }

    private var props: [String: ResolvedPropValue] {
        if applyPreviewOverrides {
            return client.effectiveProps(for: node)
        }
        return Dictionary(uniqueKeysWithValues: node.props.map { ($0.name, $0.value) })
    }

    private func triggerAction(_ action: String, args: [RuntimeValue]) {
        if let onInvokeAction {
            onInvokeAction(action, args)
        } else {
            client.invokeAction(action, args: args)
        }
    }

    private func triggerSetState(name: String, value: RuntimeValue) {
        if let onSetState {
            onSetState(name, value)
        } else {
            client.setState(name: name, value: value)
        }
    }

    private func dismissInteractively(
        isOpen: Bool,
        dismissible: Bool,
        boundStateName: String?,
        onDismiss: (name: String, args: [RuntimeValue])?
    ) {
        guard dismissible, isOpen, !dismissedForOpenCycle else { return }
        dismissedForOpenCycle = true
        if let name = boundStateName {
            triggerSetState(name: name, value: .bool(false))
        }
        if let onDismiss {
            triggerAction(onDismiss.name, args: onDismiss.args)
        }
    }

    var body: some View {
        let p = props
        let bound: (stateName: String, value: String)? = {
            if case .stateBind(let s, let v) = p["bind"] { return (s, v) }
            return nil
        }()
        let isOpen = bound?.value == "true"
        let dismissible: Bool = {
            if case .bool(let b) = p["dismissible"] { return b }
            return true
        }()
        let onDismiss: (name: String, args: [RuntimeValue])? = {
            if case .action(let name, let args) = p["on-dismiss"] { return (name, args) }
            return nil
        }()
        let widthVal = RefinelRendererHelpers.numberValue(p["width"])
        let maxW = RefinelRendererHelpers.numberValue(p["max-width"]) ?? 420
        let maxH = RefinelRendererHelpers.numberValue(p["max-height"])
        let dialogBackdropBlur = RefinelRendererHelpers.numberValue(p["backdrop-blur"]) ?? 0
        let dialogOpacity = RefinelRendererHelpers.resolveOpacityValue(p["opacity"])
        let gap = RefinelRendererHelpers.numberValue(p["gap"]) ?? 0
        let align = RefinelRendererHelpers.horizontalAlignment(from: RefinelRendererHelpers.keywordValue(p["align"]))
        let padInsets = RefinelRendererHelpers.resolvedPaddingEdges(p, defaultH: 20, defaultV: 20)
        let neutralBg = RefinelRendererHelpers.adaptiveNeutralSurface(for: activeColorScheme)
        let corners = RefinelRendererHelpers.resolvedCornerRadii(p, defaultRadius: 16)
        let borders = RefinelRendererHelpers.resolvedEdgeBorders(p)
        let borderColor = RefinelRendererHelpers.colorValue(p["border-color"], colorScheme: activeColorScheme) ?? Color.primary
        let borderStyle = RefinelRendererHelpers.resolveBorderStyle(p["border-style"])
        let layoutDir = RefinelRendererHelpers.resolveLayoutDirection(p["layout-direction"])
        let visibleChildren = RefinelRendererHelpers.filterLayoutChildren(node.children)
        let ifEntries = RefinelRendererHelpers.collectIfTransitionEntries(
            children: visibleChildren,
            effectiveProps: { child in
                applyPreviewOverrides
                    ? client.effectiveProps(for: child)
                    : Dictionary(uniqueKeysWithValues: child.props.map { ($0.name, $0.value) })
            }
        )

        Group {
            if isOpen {
                ZStack {
                    Color.black.opacity(0.4)
                        .ignoresSafeArea()
                        .onTapGesture {
                            dismissInteractively(
                                isOpen: isOpen,
                                dismissible: dismissible,
                                boundStateName: bound?.stateName,
                                onDismiss: onDismiss
                            )
                        }

                    VStack(alignment: align, spacing: gap) {
                        ForEach(visibleChildren) { child in
                            RefinelOverlayChildItem(
                                child: child,
                                client: client,
                                applyPreviewOverrides: applyPreviewOverrides,
                                onInvokeAction: onInvokeAction,
                                onSetState: onSetState
                            )
                        }
                    }
                    .modifier(RefinelIfTransitionAnimationsModifier(entries: ifEntries))
                    .padding(padInsets.edgeInsets)
                    .modifier(RefinelDialogWidthModifier(width: widthVal, maxWidth: maxW))
                    .frame(maxHeight: maxH)
                    .modifier(RefinelSheetBackdropBlurModifier(radius: dialogBackdropBlur, corners: corners))
                    .background {
                        if p["bg"] != nil {
                            RefinelBackgroundView(
                                value: p["bg"],
                                defaultColor: neutralBg,
                                colorScheme: activeColorScheme
                            )
                            .clipShape(corners.shape)
                        } else if dialogBackdropBlur <= 0 {
                            neutralBg
                                .clipShape(corners.shape)
                        }
                    }
                    #if os(macOS)
                    .background {
                        Button("") {
                            dismissInteractively(
                                isOpen: isOpen,
                                dismissible: dismissible,
                                boundStateName: bound?.stateName,
                                onDismiss: onDismiss
                            )
                        }
                        .keyboardShortcut(.cancelAction)
                        .frame(width: 0, height: 0)
                        .opacity(0)
                        .accessibilityHidden(true)
                    }
                    #endif
                    .modifier(RefinelConditionalClipFlagModifier(enabled: {
                        if case .bool(false) = p["clip"] { return false }
                        return true
                    }(), shape: corners.shape))
                    .modifier(RefinelShadowModifier(props: p, colorScheme: activeColorScheme, corners: corners))
                    .modifier(
                        RefinelEdgeBorderModifier(
                            borders: borders,
                            color: borderColor,
                            style: borderStyle,
                            corners: corners
                        )
                    )
                    .opacity(dialogOpacity ?? 1.0)
                    .padding(.horizontal, 24)
                    .modifier(RefinelLayoutDirectionModifier(direction: layoutDir))
                    .accessibilityAddTraits(.isModal)
                }
                .id(node.id)
            }
        }
        .onChange(of: isOpen) { _, nowOpen in
            if nowOpen {
                dismissedForOpenCycle = false
            }
        }
    }
}

private struct RefinelOverlayChildItem: View {
    let child: RenderNode
    let client: RefinelDevClient
    let applyPreviewOverrides: Bool
    let onInvokeAction: ((String, [RuntimeValue]) -> Void)?
    let onSetState: ((String, RuntimeValue) -> Void)?

    private func effectiveProps(for target: RenderNode) -> [String: ResolvedPropValue] {
        if applyPreviewOverrides {
            return client.effectiveProps(for: target)
        }
        return Dictionary(uniqueKeysWithValues: target.props.map { ($0.name, $0.value) })
    }

    @ViewBuilder
    var body: some View {
        if child.kind == "if" {
            let ifProps = effectiveProps(for: child)
            let transition = RefinelRendererHelpers.resolveIfTransition(ifProps["transition"])
            if let active = child.children.first {
                let z = RefinelRendererHelpers.resolvedZIndex(effectiveProps(for: active))
                if let transition {
                    RefinelNodeRenderer(
                        node: active,
                        client: client,
                        isRoot: false,
                        applyPreviewOverrides: applyPreviewOverrides,
                        onInvokeAction: onInvokeAction,
                        onSetState: onSetState
                    )
                    .id("\(child.id):\(child.activeBranch ?? true):\(active.id)")
                    .zIndex(z)
                    .transition(transition)
                } else {
                    RefinelNodeRenderer(
                        node: active,
                        client: client,
                        isRoot: false,
                        applyPreviewOverrides: applyPreviewOverrides,
                        onInvokeAction: onInvokeAction,
                        onSetState: onSetState
                    )
                    .zIndex(z)
                }
            }
        } else {
            let z = RefinelRendererHelpers.resolvedZIndex(effectiveProps(for: child))
            RefinelNodeRenderer(
                node: child,
                client: client,
                isRoot: false,
                applyPreviewOverrides: applyPreviewOverrides,
                onInvokeAction: onInvokeAction,
                onSetState: onSetState
            )
            .zIndex(z)
        }
    }
}

// MARK: - TextArea & PasswordField with Unicode-Scalar `:max-length` (M9)

struct RefinelTextAreaView: View {
    let stateName: String?
    let externalValue: String
    let placeholder: String
    let disabled: Bool
    let isItalic: Bool
    let isTabularNums: Bool
    let rows: Double
    let font: Font
    let fgColor: Color
    let bgProp: ResolvedPropValue?
    let corners: RefinelCornerRadii
    let borders: RefinelEdgeBorders
    let borderColor: Color
    let borderStyle: RefinelBorderStyle
    let props: [String: ResolvedPropValue]
    let colorScheme: ColorScheme
    let marginInsets: EdgeInsets
    let maxLength: Int?
    let keyboardTypeProp: ResolvedPropValue?
    let widthFill: Bool
    let heightFill: Bool
    let onSetState: (String, RuntimeValue) -> Void

    @State private var localText: String
    @State private var lastSentText: String
    @State private var pendingEchoValues: [String] = []

    init(
        stateName: String?,
        externalValue: String,
        placeholder: String,
        disabled: Bool,
        isItalic: Bool,
        isTabularNums: Bool,
        rows: Double,
        font: Font,
        fgColor: Color,
        bgProp: ResolvedPropValue?,
        corners: RefinelCornerRadii,
        borders: RefinelEdgeBorders,
        borderColor: Color,
        borderStyle: RefinelBorderStyle,
        props: [String: ResolvedPropValue],
        colorScheme: ColorScheme,
        marginInsets: EdgeInsets,
        maxLength: Int?,
        keyboardTypeProp: ResolvedPropValue?,
        widthFill: Bool = false,
        heightFill: Bool = false,
        onSetState: @escaping (String, RuntimeValue) -> Void
    ) {
        self.stateName = stateName
        self.externalValue = externalValue
        self.placeholder = placeholder
        self.disabled = disabled
        self.isItalic = isItalic
        self.isTabularNums = isTabularNums
        self.rows = rows
        self.font = font
        self.fgColor = fgColor
        self.bgProp = bgProp
        self.corners = corners
        self.borders = borders
        self.borderColor = borderColor
        self.borderStyle = borderStyle
        self.props = props
        self.colorScheme = colorScheme
        self.marginInsets = marginInsets
        self.maxLength = maxLength
        self.keyboardTypeProp = keyboardTypeProp
        self.widthFill = widthFill
        self.heightFill = heightFill
        self.onSetState = onSetState
        _localText = State(initialValue: externalValue)
        _lastSentText = State(initialValue: externalValue)
    }

    var body: some View {
        ZStack(alignment: .topLeading) {
            TextEditor(text: $localText)
                .font(font)
                .italic(isItalic)
                .modifier(RefinelTabularNumsModifier(enabled: isTabularNums))
                .foregroundStyle(fgColor)
                .scrollContentBackground(.hidden)
                .modifier(RefinelKeyboardTypeModifier(prop: keyboardTypeProp))
                .frame(minHeight: max(60, rows * 22))
                .disabled(disabled)
            if localText.isEmpty && !placeholder.isEmpty {
                Text(placeholder)
                    .font(font)
                    .italic(isItalic)
                    .foregroundStyle(.secondary.opacity(0.6))
                    .padding(.top, 8)
                    .padding(.leading, 5)
                    .allowsHitTesting(false)
            }
        }
        .padding(8)
        .frame(
            maxWidth: widthFill ? .infinity : nil,
            maxHeight: heightFill ? .infinity : nil
        )
        .background {
            RefinelBackgroundView(
                value: bgProp,
                defaultColor: Color.secondary.opacity(0.08),
                colorScheme: colorScheme
            )
        }
        .clipShape(corners.shape)
        .modifier(RefinelShadowModifier(props: props, colorScheme: colorScheme, corners: corners))
        .modifier(
            RefinelEdgeBorderModifier(
                borders: borders,
                color: borderColor,
                style: borderStyle,
                corners: corners
            )
        )
        .opacity(disabled ? 0.5 : 1.0)
        .padding(marginInsets)
        .onChange(of: localText) { _, newValue in
            if let maxLength {
                let truncated = RefinelRendererHelpers.truncateUnicodeScalars(newValue, maxLength: maxLength)
                if truncated != newValue {
                    localText = truncated
                    return
                }
            }
            guard !disabled, newValue != lastSentText else { return }
            lastSentText = newValue
            if let stateName {
                pendingEchoValues.append(newValue)
                if pendingEchoValues.count > 32 {
                    pendingEchoValues.removeFirst(pendingEchoValues.count - 32)
                }
                onSetState(stateName, .string(newValue))
            }
        }
        .onChange(of: externalValue) { _, incoming in
            if let echoIndex = pendingEchoValues.firstIndex(of: incoming) {
                pendingEchoValues.removeSubrange(0...echoIndex)
                return
            }
            pendingEchoValues.removeAll()
            lastSentText = incoming
            if localText != incoming {
                localText = incoming
            }
        }
        .onChange(of: stateName) { _, _ in
            pendingEchoValues.removeAll()
            lastSentText = externalValue
            localText = externalValue
        }
    }
}

private struct RefinelSheetBackdropBlurModifier: ViewModifier {
    let radius: CGFloat
    var corners: RefinelCornerRadii? = nil

    @ViewBuilder
    func body(content: Content) -> some View {
        if radius <= 0 {
            content
        } else if let corners {
            if radius <= 8 {
                content.background(.ultraThinMaterial, in: corners.shape)
            } else if radius <= 16 {
                content.background(.thinMaterial, in: corners.shape)
            } else if radius <= 28 {
                content.background(.regularMaterial, in: corners.shape)
            } else {
                content.background(.thickMaterial, in: corners.shape)
            }
        } else if radius <= 8 {
            content.background(.ultraThinMaterial)
        } else if radius <= 16 {
            content.background(.thinMaterial)
        } else if radius <= 28 {
            content.background(.regularMaterial)
        } else {
            content.background(.thickMaterial)
        }
    }
}

private struct RefinelConditionalClipFlagModifier<S: Shape>: ViewModifier {
    let enabled: Bool
    let shape: S

    @ViewBuilder
    func body(content: Content) -> some View {
        if enabled {
            content.clipShape(shape)
        } else {
            content
        }
    }
}

struct RefinelPasswordFieldView: View {
    let stateName: String?
    let externalValue: String
    let placeholder: String
    let disabled: Bool
    let isItalic: Bool
    let isTabularNums: Bool
    let submitLabel: SubmitLabel
    let font: Font
    let fgColor: Color
    let bgProp: ResolvedPropValue?
    let corners: RefinelCornerRadii
    let borders: RefinelEdgeBorders
    let borderColor: Color
    let borderStyle: RefinelBorderStyle
    let props: [String: ResolvedPropValue]
    let colorScheme: ColorScheme
    let padInsets: EdgeInsets
    let marginInsets: EdgeInsets
    let maxLength: Int?
    let widthFill: Bool
    let heightFill: Bool
    let onSetState: (String, RuntimeValue) -> Void
    let onSubmit: (() -> Void)?

    @State private var localText: String
    @State private var lastSentText: String
    @State private var pendingEchoValues: [String] = []

    init(
        stateName: String?,
        externalValue: String,
        placeholder: String,
        disabled: Bool,
        isItalic: Bool,
        isTabularNums: Bool,
        submitLabel: SubmitLabel,
        font: Font,
        fgColor: Color,
        bgProp: ResolvedPropValue?,
        corners: RefinelCornerRadii,
        borders: RefinelEdgeBorders,
        borderColor: Color,
        borderStyle: RefinelBorderStyle,
        props: [String: ResolvedPropValue],
        colorScheme: ColorScheme,
        padInsets: EdgeInsets,
        marginInsets: EdgeInsets,
        maxLength: Int?,
        widthFill: Bool = false,
        heightFill: Bool = false,
        onSetState: @escaping (String, RuntimeValue) -> Void,
        onSubmit: (() -> Void)?
    ) {
        self.stateName = stateName
        self.externalValue = externalValue
        self.placeholder = placeholder
        self.disabled = disabled
        self.isItalic = isItalic
        self.isTabularNums = isTabularNums
        self.submitLabel = submitLabel
        self.font = font
        self.fgColor = fgColor
        self.bgProp = bgProp
        self.corners = corners
        self.borders = borders
        self.borderColor = borderColor
        self.borderStyle = borderStyle
        self.props = props
        self.colorScheme = colorScheme
        self.padInsets = padInsets
        self.marginInsets = marginInsets
        self.maxLength = maxLength
        self.widthFill = widthFill
        self.heightFill = heightFill
        self.onSetState = onSetState
        self.onSubmit = onSubmit
        _localText = State(initialValue: externalValue)
        _lastSentText = State(initialValue: externalValue)
    }

    var body: some View {
        SecureField(placeholder, text: $localText)
            .textFieldStyle(.plain)
            .font(font)
            .italic(isItalic)
            .modifier(RefinelTabularNumsModifier(enabled: isTabularNums))
            .foregroundStyle(fgColor)
            .submitLabel(submitLabel)
            .disabled(disabled)
            .padding(padInsets)
            .frame(
                maxWidth: widthFill ? .infinity : nil,
                maxHeight: heightFill ? .infinity : nil
            )
            .background {
                RefinelBackgroundView(
                    value: bgProp,
                    defaultColor: Color.secondary.opacity(0.08),
                    colorScheme: colorScheme
                )
            }
            .clipShape(corners.shape)
            .modifier(RefinelShadowModifier(props: props, colorScheme: colorScheme, corners: corners))
            .modifier(
                RefinelEdgeBorderModifier(
                    borders: borders,
                    color: borderColor,
                    style: borderStyle,
                    corners: corners
                )
            )
            .opacity(disabled ? 0.5 : 1.0)
            .padding(marginInsets)
            .onSubmit {
                onSubmit?()
            }
            .onChange(of: localText) { _, newValue in
                if let maxLength {
                    let truncated = RefinelRendererHelpers.truncateUnicodeScalars(newValue, maxLength: maxLength)
                    if truncated != newValue {
                        localText = truncated
                        return
                    }
                }
                guard !disabled, newValue != lastSentText else { return }
                lastSentText = newValue
                if let stateName {
                    pendingEchoValues.append(newValue)
                    if pendingEchoValues.count > 32 {
                        pendingEchoValues.removeFirst(pendingEchoValues.count - 32)
                    }
                    onSetState(stateName, .string(newValue))
                }
            }
            .onChange(of: externalValue) { _, incoming in
                if let echoIndex = pendingEchoValues.firstIndex(of: incoming) {
                    pendingEchoValues.removeSubrange(0...echoIndex)
                    return
                }
                pendingEchoValues.removeAll()
                lastSentText = incoming
                if localText != incoming {
                    localText = incoming
                }
            }
            .onChange(of: stateName) { _, _ in
                pendingEchoValues.removeAll()
                lastSentText = externalValue
                localText = externalValue
            }
    }
}
