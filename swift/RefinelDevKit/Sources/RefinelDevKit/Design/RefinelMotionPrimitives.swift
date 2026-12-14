import SwiftUI

/// Centralized Apple-calibrated spring physics and transitions for RefinelDevKit.
public enum RefinelMotion {
    public static var segmentedSpring: Animation {
        .spring(response: 0.28, dampingFraction: 0.82)
    }

    public static var pressSpring: Animation {
        .spring(response: 0.22, dampingFraction: 0.72)
    }

    public static var popoverPresentationSpring: Animation {
        .spring(response: 0.30, dampingFraction: 0.82)
    }

    public static var popoverAnchorSpring: Animation {
        .spring(response: 0.30, dampingFraction: 0.84)
    }

    public static var selectionSnappy: Animation {
        .snappy(duration: 0.22)
    }

    public static var toastSpring: Animation {
        .spring(response: 0.32, dampingFraction: 0.84)
    }

    public static var comparisonSpring: Animation {
        .spring(response: 0.34, dampingFraction: 0.86)
    }

    public static var hoverTransition: Animation {
        .easeOut(duration: 0.14)
    }

    public static var popoverTransition: AnyTransition {
        .asymmetric(
            insertion: .scale(scale: 0.94, anchor: .topLeading).combined(with: .opacity),
            removal: .scale(scale: 0.96, anchor: .topLeading).combined(with: .opacity)
        )
    }

    public static var selectionPillTransition: AnyTransition {
        .scale(scale: 0.88).combined(with: .opacity)
    }

    public static var toastTransition: AnyTransition {
        .move(edge: .bottom).combined(with: .opacity)
    }

    public static var comparisonTransition: AnyTransition {
        .opacity.combined(with: .scale(scale: 0.98))
    }
}

// MARK: - Tactile Spring Press & Hover Button Style

/// Borderless SwiftUI button style with spring press scaling and subtle macOS hover fill feedback.
public struct RefinelSpringButtonStyle<HoverShape: Shape>: ButtonStyle {
    public let shape: HoverShape
    public let isAccent: Bool
    public let pressedScale: CGFloat

    public init(
        shape: HoverShape,
        isAccent: Bool = false,
        pressedScale: CGFloat = 0.965
    ) {
        self.shape = shape
        self.isAccent = isAccent
        self.pressedScale = pressedScale
    }

    public func makeBody(configuration: Configuration) -> some View {
        RefinelSpringButtonBody(
            configuration: configuration,
            shape: shape,
            isAccent: isAccent,
            pressedScale: pressedScale
        )
    }
}

public extension RefinelSpringButtonStyle where HoverShape == Capsule {
    init(isAccent: Bool = false, pressedScale: CGFloat = 0.965) {
        self.init(shape: Capsule(), isAccent: isAccent, pressedScale: pressedScale)
    }
}

private struct RefinelSpringButtonBody<HoverShape: Shape>: View {
    let configuration: ButtonStyleConfiguration
    let shape: HoverShape
    let isAccent: Bool
    let pressedScale: CGFloat

    @Environment(\.isEnabled) private var isEnabled
    @State private var isHovered: Bool = false

    private var interactiveOverlayColor: Color {
        guard isEnabled else { return .clear }
        if configuration.isPressed {
            return isAccent ? Color.black.opacity(0.08) : Color.primary.opacity(0.09)
        }
        if isHovered {
            return isAccent ? Color.white.opacity(0.11) : Color.primary.opacity(0.06)
        }
        return .clear
    }

    var body: some View {
        configuration.label
            .overlay {
                shape
                    .fill(interactiveOverlayColor)
                    .allowsHitTesting(false)
            }
            .contentShape(shape)
            .scaleEffect((isEnabled && configuration.isPressed) ? pressedScale : 1.0)
            .animation(RefinelMotion.pressSpring, value: configuration.isPressed)
            .animation(RefinelMotion.hoverTransition, value: isHovered)
            .onHover { hovering in
                isHovered = hovering
            }
    }
}

// MARK: - Borderless Hover Feedback Modifier for Menus

/// Adds subtle hover highlight and gentle press lift to borderless SwiftUI menu triggers.
public struct RefinelHoverSurfaceModifier<SurfaceShape: Shape>: ViewModifier {
    public let shape: SurfaceShape
    public let isAccent: Bool

    @State private var isHovered: Bool = false

    public init(shape: SurfaceShape, isAccent: Bool = false) {
        self.shape = shape
        self.isAccent = isAccent
    }

    private var hoverColor: Color {
        guard isHovered else { return .clear }
        return isAccent ? Color.white.opacity(0.11) : Color.primary.opacity(0.06)
    }

    public func body(content: Content) -> some View {
        content
            .overlay {
                shape
                    .fill(hoverColor)
                    .allowsHitTesting(false)
            }
            .contentShape(shape)
            .animation(RefinelMotion.hoverTransition, value: isHovered)
            .onHover { hovering in
                isHovered = hovering
            }
    }
}

public extension View {
    func refinelHoverSurface<S: Shape>(in shape: S, isAccent: Bool = false) -> some View {
        modifier(RefinelHoverSurfaceModifier(shape: shape, isAccent: isAccent))
    }
}

// MARK: - Borderless Fluid Spring Sliding Segmented Control

public struct RefinelSegmentedOption<Value: Hashable & Sendable>: Identifiable, Sendable {
    public let value: Value
    public let title: String

    public var id: Value { value }

    public init(value: Value, title: String) {
        self.value = value
        self.title = title
    }
}

public enum RefinelSegmentedControlStyle: Sendable, Equatable {
    case capsule
    case rounded(cornerRadius: CGFloat)
}

/// Reusable borderless segmented control with `@Namespace` + `.matchedGeometryEffect` spring thumb.
public struct RefinelSegmentedControl<Value: Hashable & Sendable>: View {
    public let options: [RefinelSegmentedOption<Value>]
    public let selection: Value?
    public let style: RefinelSegmentedControlStyle
    public let fontSize: CGFloat
    public let horizontalPadding: CGFloat
    public let verticalPadding: CGFloat
    public let minimumScaleFactor: CGFloat
    public let expandsEqually: Bool
    public let onSelect: (Value) -> Void

    @Environment(\.colorScheme) private var colorScheme
    @Namespace private var thumbNamespace
    @State private var hoveredValue: Value?

    public init(
        options: [RefinelSegmentedOption<Value>],
        selection: Value?,
        style: RefinelSegmentedControlStyle = .rounded(cornerRadius: 9),
        fontSize: CGFloat = 12,
        horizontalPadding: CGFloat = 10,
        verticalPadding: CGFloat = 5,
        minimumScaleFactor: CGFloat = 0.8,
        expandsEqually: Bool = true,
        onSelect: @escaping (Value) -> Void
    ) {
        self.options = options
        self.selection = selection
        self.style = style
        self.fontSize = fontSize
        self.horizontalPadding = horizontalPadding
        self.verticalPadding = verticalPadding
        self.minimumScaleFactor = minimumScaleFactor
        self.expandsEqually = expandsEqually
        self.onSelect = onSelect
    }

    private var trackPadding: CGFloat {
        switch style {
        case .capsule: return 2
        case .rounded: return 2.5
        }
    }

    private var trackFill: Color {
        colorScheme == .dark
            ? Color.white.opacity(0.09)
            : Color.primary.opacity(0.06)
    }

    private var thumbFill: Color {
        colorScheme == .dark
            ? Color.white.opacity(0.18)
            : Color.white
    }

    private var hoverFill: Color {
        colorScheme == .dark
            ? Color.white.opacity(0.06)
            : Color.primary.opacity(0.045)
    }

    public var body: some View {
        HStack(spacing: 2) {
            ForEach(options) { option in
                segmentButton(for: option)
            }
        }
        .padding(trackPadding)
        .background {
            trackShape
                .fill(trackFill)
        }
        .animation(RefinelMotion.segmentedSpring, value: selection)
    }

    @ViewBuilder
    private func segmentButton(for option: RefinelSegmentedOption<Value>) -> some View {
        let isSelected = selection == option.value
        let isHovered = hoveredValue == option.value

        Button {
            withAnimation(RefinelMotion.segmentedSpring) {
                onSelect(option.value)
            }
        } label: {
            Text(option.title)
                .font(.system(size: fontSize, weight: isSelected ? .semibold : .medium))
                .lineLimit(1)
                .minimumScaleFactor(minimumScaleFactor)
                .foregroundStyle(isSelected ? AnyShapeStyle(.primary) : (isHovered ? AnyShapeStyle(.primary.opacity(0.84)) : AnyShapeStyle(.secondary)))
                .frame(maxWidth: expandsEqually ? .infinity : nil)
                .padding(.horizontal, horizontalPadding)
                .padding(.vertical, verticalPadding)
                .contentShape(Rectangle())
        }
        .buttonStyle(RefinelSegmentedItemButtonStyle())
        .background {
            ZStack {
                if !isSelected && isHovered {
                    thumbShape
                        .fill(hoverFill)
                        .transition(.opacity)
                }

                if isSelected {
                    thumbShape
                        .fill(thumbFill)
                        .shadow(
                            color: Color.black.opacity(colorScheme == .dark ? 0.28 : 0.10),
                            radius: 3,
                            y: 1
                        )
                        .shadow(
                            color: Color.black.opacity(colorScheme == .dark ? 0.10 : 0.04),
                            radius: 0.75,
                            y: 0.5
                        )
                        .matchedGeometryEffect(id: "thumb", in: thumbNamespace)
                }
            }
        }
        .animation(RefinelMotion.hoverTransition, value: isHovered)
        .onHover { hovering in
            if hovering {
                hoveredValue = option.value
            } else if hoveredValue == option.value {
                hoveredValue = nil
            }
        }
    }

    private var trackShape: AnyShape {
        switch style {
        case .capsule:
            return AnyShape(Capsule())
        case .rounded(let cornerRadius):
            return AnyShape(RoundedRectangle(cornerRadius: cornerRadius, style: .continuous))
        }
    }

    private var thumbShape: AnyShape {
        switch style {
        case .capsule:
            return AnyShape(Capsule())
        case .rounded(let cornerRadius):
            return AnyShape(RoundedRectangle(cornerRadius: max(4, cornerRadius - trackPadding), style: .continuous))
        }
    }
}

private struct RefinelSegmentedItemButtonStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .scaleEffect(configuration.isPressed ? 0.965 : 1.0)
            .animation(RefinelMotion.pressSpring, value: configuration.isPressed)
    }
}

// MARK: - Borderless Smooth Stepped Track Slider

/// Sleek, borderless SwiftUI track slider for discrete ordered steps (e.g. font weight)
/// without macOS native vertical tick-bar clutter.
public struct RefinelSteppedTrackSlider: View {
    public let stepCount: Int
    public let selectedIndex: Int
    public let onStepChanged: (Int) -> Void
    public let onCommit: (Int) -> Void
    public let onEditingChanged: ((Bool) -> Void)?

    @Environment(\.colorScheme) private var colorScheme
    @State private var dragFraction: Double?
    @State private var lastDraggedIndex: Int?
    @State private var isHovered: Bool = false

    private let trackHeight: CGFloat = 4
    private let thumbDiameter: CGFloat = 16

    public init(
        stepCount: Int,
        selectedIndex: Int,
        onStepChanged: @escaping (Int) -> Void,
        onCommit: @escaping (Int) -> Void,
        onEditingChanged: ((Bool) -> Void)? = nil
    ) {
        self.stepCount = max(1, stepCount)
        self.selectedIndex = selectedIndex
        self.onStepChanged = onStepChanged
        self.onCommit = onCommit
        self.onEditingChanged = onEditingChanged
    }

    private var maxStepIndex: Int {
        max(0, stepCount - 1)
    }

    private var clampedSelectedIndex: Int {
        min(max(selectedIndex, 0), maxStepIndex)
    }

    private var activeFraction: Double {
        if let dragFraction {
            return dragFraction
        }
        guard maxStepIndex > 0 else { return 0 }
        return Double(clampedSelectedIndex) / Double(maxStepIndex)
    }

    private var trackBackgroundColor: Color {
        colorScheme == .dark
            ? Color.white.opacity(0.14)
            : Color.primary.opacity(0.11)
    }

    private var thumbScale: CGFloat {
        if dragFraction != nil {
            return 1.08
        }
        if isHovered {
            return 1.04
        }
        return 1.0
    }

    public var body: some View {
        GeometryReader { proxy in
            let width = max(proxy.size.width, thumbDiameter)
            let usableTravel = max(1, width - thumbDiameter)
            let thumbCenterX = (thumbDiameter * 0.5) + CGFloat(activeFraction) * usableTravel
            let fillWidth = max(trackHeight, thumbCenterX)

            ZStack(alignment: .leading) {
                Capsule()
                    .fill(trackBackgroundColor)
                    .frame(height: trackHeight)

                Capsule()
                    .fill(Color.accentColor)
                    .frame(width: fillWidth, height: trackHeight)

                Circle()
                    .fill(Color.white)
                    .frame(width: thumbDiameter, height: thumbDiameter)
                    .shadow(color: Color.black.opacity(colorScheme == .dark ? 0.34 : 0.14), radius: 1.5, y: 0.5)
                    .shadow(color: Color.black.opacity(colorScheme == .dark ? 0.42 : 0.18), radius: 4, y: 1.5)
                    .scaleEffect(thumbScale)
                    .position(x: thumbCenterX, y: proxy.size.height * 0.5)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .contentShape(Rectangle())
            .animation(dragFraction == nil ? RefinelMotion.selectionSnappy : nil, value: activeFraction)
            .animation(RefinelMotion.pressSpring, value: dragFraction != nil)
            .animation(RefinelMotion.hoverTransition, value: isHovered)
            .onHover { hovering in
                isHovered = hovering
            }
            .gesture(
                DragGesture(minimumDistance: 0)
                    .onChanged { value in
                        if dragFraction == nil {
                            onEditingChanged?(true)
                        }
                        let rawFraction = Double((value.location.x - thumbDiameter * 0.5) / usableTravel)
                        let clampedFraction = min(max(rawFraction, 0), 1)
                        dragFraction = clampedFraction

                        let snappedIndex = Int((clampedFraction * Double(maxStepIndex)).rounded())
                        if snappedIndex != lastDraggedIndex {
                            lastDraggedIndex = snappedIndex
                            onStepChanged(snappedIndex)
                        }
                    }
                    .onEnded { value in
                        let rawFraction = Double((value.location.x - thumbDiameter * 0.5) / usableTravel)
                        let clampedFraction = min(max(rawFraction, 0), 1)
                        let finalIndex = Int((clampedFraction * Double(maxStepIndex)).rounded())
                        dragFraction = nil
                        lastDraggedIndex = nil
                        onStepChanged(finalIndex)
                        onCommit(finalIndex)
                        onEditingChanged?(false)
                    }
            )
        }
        .frame(height: 22)
    }
}
