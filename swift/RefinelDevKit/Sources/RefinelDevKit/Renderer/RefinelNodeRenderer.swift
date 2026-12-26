import SwiftUI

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
    let minWidth: CGFloat?
    let maxWidth: CGFloat?
    let minHeight: CGFloat?
    let maxHeight: CGFloat?
    let minWidthPercent: Double?
    let maxWidthPercent: Double?
    let minHeightPercent: Double?
    let maxHeightPercent: Double?
    let widthFill: Bool
    let heightFill: Bool
    let aspectRatio: CGFloat?
    let alignment: Alignment

    @Environment(\.refinelParentSize) private var parentSize

    @ViewBuilder
    func body(content: Content) -> some View {
        let resolvedMinW = minWidth ?? minWidthPercent.map { parentSize.width * CGFloat($0) / 100.0 }
        let resolvedMaxW = maxWidth ?? maxWidthPercent.map { parentSize.width * CGFloat($0) / 100.0 }
        let resolvedMinH = minHeight ?? minHeightPercent.map { parentSize.height * CGFloat($0) / 100.0 }
        let resolvedMaxH = maxHeight ?? maxHeightPercent.map { parentSize.height * CGFloat($0) / 100.0 }

        let aspectApplied = Group {
            if let aspectRatio, aspectRatio > 0 {
                content
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: alignment)
                    .aspectRatio(aspectRatio, contentMode: .fit)
            } else {
                content
            }
        }
        let filled = Group {
            if widthFill || heightFill {
                aspectApplied.frame(
                    maxWidth: widthFill ? .infinity : nil,
                    maxHeight: heightFill ? .infinity : nil,
                    alignment: alignment
                )
            } else {
                aspectApplied
            }
        }
        if resolvedMinW != nil || resolvedMaxW != nil || resolvedMinH != nil || resolvedMaxH != nil {
            filled.frame(
                minWidth: resolvedMinW,
                maxWidth: resolvedMaxW,
                minHeight: resolvedMinH,
                maxHeight: resolvedMaxH,
                alignment: alignment
            )
        } else {
            filled
        }
    }
}

extension View {
    fileprivate func refinelProvideParentSize(alignment: Alignment = .center) -> some View {
        modifier(RefinelProvideParentSizeModifier(alignment: alignment))
    }

    fileprivate func refinelPercentSize(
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

    fileprivate func refinelSizeConstraints(
        minWidth: CGFloat? = nil,
        maxWidth: CGFloat? = nil,
        minHeight: CGFloat? = nil,
        maxHeight: CGFloat? = nil,
        minWidthPercent: Double? = nil,
        maxWidthPercent: Double? = nil,
        minHeightPercent: Double? = nil,
        maxHeightPercent: Double? = nil,
        widthFill: Bool = false,
        heightFill: Bool = false,
        aspectRatio: CGFloat? = nil,
        alignment: Alignment = .center
    ) -> some View {
        modifier(
            RefinelSizeConstraintsModifier(
                minWidth: minWidth,
                maxWidth: maxWidth,
                minHeight: minHeight,
                maxHeight: maxHeight,
                minWidthPercent: minWidthPercent,
                maxWidthPercent: maxWidthPercent,
                minHeightPercent: minHeightPercent,
                maxHeightPercent: maxHeightPercent,
                widthFill: widthFill,
                heightFill: heightFill,
                aspectRatio: aspectRatio,
                alignment: alignment
            )
        )
    }
}

private func subtreeHasPercentSize(_ node: RenderNode) -> Bool {
    for propName in ["width", "height", "min-width", "max-width", "min-height", "max-height"] {
        if case .percent = node.prop(named: propName)?.value { return true }
    }
    return node.children.contains(where: subtreeHasPercentSize)
}

/// Typography descriptor and SwiftUI `Font` resolver shared between renderer and tests.
public enum RefinelFontDescriptor: Equatable, Sendable {
    case system(design: String, size: CGFloat, weight: String)
    case custom(name: String, size: CGFloat, weight: String)

    public var swiftUIFont: Font {
        switch self {
        case .system(let design, let size, let weight):
            let resolvedWeight = RefinelTypography.fontWeight(from: weight) ?? .regular
            let resolvedDesign = RefinelTypography.fontDesign(from: design) ?? .default
            return .system(size: size, weight: resolvedWeight, design: resolvedDesign)
        case .custom(let name, let size, let weight):
            let resolvedWeight = RefinelTypography.fontWeight(from: weight) ?? .regular
            return .custom(name, size: size).weight(resolvedWeight)
        }
    }
}

public enum RefinelTypography {
    public static func descriptor(
        fontProp: ResolvedPropValue?,
        size: CGFloat,
        weightKeyword: String?,
        defaultWeight: String = "regular"
    ) -> RefinelFontDescriptor {
        let normalizedWeight = normalizeKeyword(weightKeyword) ?? defaultWeight
        switch fontProp {
        case .keyword(let raw):
            let cleaned = normalizeKeyword(raw) ?? "system"
            return .system(design: canonicalPresetDesign(cleaned), size: size, weight: normalizedWeight)
        case .string(let fontName):
            let trimmed = fontName.trimmingCharacters(in: .whitespacesAndNewlines)
            if !trimmed.isEmpty {
                return .custom(name: trimmed, size: size, weight: normalizedWeight)
            }
            return .system(design: "system", size: size, weight: normalizedWeight)
        default:
            return .system(design: "system", size: size, weight: normalizedWeight)
        }
    }

    public static func resolveFont(
        fontProp: ResolvedPropValue?,
        size: CGFloat,
        weightKeyword: String?,
        defaultWeight: String = "regular"
    ) -> Font {
        descriptor(
            fontProp: fontProp,
            size: size,
            weightKeyword: weightKeyword,
            defaultWeight: defaultWeight
        ).swiftUIFont
    }

    public static func canonicalPresetDesign(_ raw: String) -> String {
        switch raw.lowercased() {
        case "default", "system": return "system"
        case "rounded": return "rounded"
        case "serif": return "serif"
        case "mono", "monospaced": return "mono"
        default: return "system"
        }
    }

    public static func fontDesign(from keyword: String?) -> Font.Design? {
        switch normalizeKeyword(keyword)?.lowercased() {
        case "default", "system": return .default
        case "rounded": return .rounded
        case "serif": return .serif
        case "monospaced", "mono": return .monospaced
        default: return nil
        }
    }

    public static func fontWeight(from keyword: String?) -> Font.Weight? {
        switch normalizeKeyword(keyword)?.lowercased() {
        case "ultralight", "ultra-light": return .ultraLight
        case "thin": return .thin
        case "light": return .light
        case "regular": return .regular
        case "medium": return .medium
        case "semibold", "semi-bold": return .semibold
        case "bold": return .bold
        case "heavy": return .heavy
        case "black": return .black
        default: return nil
        }
    }

    public static func normalizeKeyword(_ raw: String?) -> String? {
        guard let raw else { return nil }
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return nil }
        return trimmed.hasPrefix(":") ? String(trimmed.dropFirst()) : trimmed
    }
}

/// Text wrapping mode shared by the renderer and inspector editors.
public enum RefinelTextWrap: String, Sendable {
    case wrap
    case nowrap
    case ellipsis

    public static func resolve(_ value: ResolvedPropValue?) -> RefinelTextWrap {
        switch value {
        case .keyword(let raw), .string(let raw):
            return resolveKeyword(raw)
        case .bool(let enabled):
            return enabled ? .wrap : .nowrap
        default:
            return .wrap
        }
    }

    public static func resolveKeyword(_ raw: String?) -> RefinelTextWrap {
        switch RefinelTypography.normalizeKeyword(raw)?.lowercased() {
        case "nowrap": return .nowrap
        case "ellipsis": return .ellipsis
        default: return .wrap
        }
    }
}

private struct RefinelTextWrapModifier: ViewModifier {
    let wrap: RefinelTextWrap

    @ViewBuilder
    func body(content: Content) -> some View {
        switch wrap {
        case .wrap:
            content
        case .nowrap:
            content
                .lineLimit(1)
                .fixedSize(horizontal: true, vertical: false)
        case .ellipsis:
            content
                .lineLimit(1)
                .truncationMode(.tail)
        }
    }
}

/// Abstract `:icon/<name>` to native SF Symbols mapper (zero bundled icon asset files).
public enum RefinelIcons {
    public static let knownNames: [String] = [
        "copy",
        "plus",
        "check",
        "trash",
        "edit",
        "search",
        "settings",
        "close",
        "arrow-right",
        "sparkles",
        "refresh",
        "share",
        "heart",
        "star",
        "info"
    ]

    public static func normalize(_ raw: String) -> String {
        var cleaned = raw.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if cleaned.hasPrefix(":icon/") {
            cleaned = String(cleaned.dropFirst(":icon/".count))
        } else if cleaned.hasPrefix("icon/") {
            cleaned = String(cleaned.dropFirst("icon/".count))
        } else if cleaned.hasPrefix(":") {
            cleaned = String(cleaned.dropFirst())
        }
        return cleaned
    }

    public static func sfSymbolName(for abstractName: String) -> String {
        switch normalize(abstractName) {
        case "copy": return "doc.on.doc"
        case "plus": return "plus"
        case "check": return "checkmark"
        case "trash", "trash-2": return "trash"
        case "edit", "square-pen": return "pencil"
        case "search": return "magnifyingglass"
        case "settings": return "gearshape"
        case "close", "x": return "xmark"
        case "arrow-right": return "arrow.right"
        case "arrow-left": return "arrow.left"
        case "arrow-up": return "arrow.up"
        case "arrow-down": return "arrow.down"
        case "sparkles": return "sparkles"
        case "refresh", "refresh-cw": return "arrow.clockwise"
        case "share": return "square.and.arrow.up"
        case "heart": return "heart"
        case "star": return "star"
        case "info": return "info.circle"
        case "house", "home": return "house"
        case "user": return "person"
        case "users": return "person.2"
        case "bell": return "bell"
        case "mail": return "envelope"
        case "calendar": return "calendar"
        case "camera": return "camera"
        case "image": return "photo"
        case "download": return "arrow.down.circle"
        case "upload": return "arrow.up.circle"
        case "link": return "link"
        case "lock": return "lock"
        case "eye": return "eye"
        case "clock": return "clock"
        case "play": return "play.fill"
        case "pause": return "pause.fill"
        case "bookmark": return "bookmark"
        case "folder": return "folder"
        case "file": return "doc"
        case "menu": return "line.3.horizontal"
        case "sun": return "sun.max"
        case "moon": return "moon"
        case "cloud": return "cloud"
        case "wifi": return "wifi"
        case "battery": return "battery.100"
        case "send": return "paperplane"
        case "shopping-cart": return "cart"
        case "credit-card": return "creditcard"
        case "gift": return "gift"
        case "trophy": return "trophy"
        case "flag": return "flag"
        case "map-pin": return "mappin.and.ellipse"
        case "phone": return "phone"
        case "smile": return "face.smiling"
        case "list": return "list.bullet"
        case "globe": return "globe"
        default: return "circle"
        }
    }
}

/// Recursively renders a Refinel `RenderNode` tree with visual parity to compiled SwiftUI,
/// merging 60fps remote preview overrides from GPUI Studio.
public struct RefinelNodeRenderer: View {
    public let node: RenderNode
    public let client: RefinelDevClient
    public let isRoot: Bool
    public let applyPreviewOverrides: Bool
    public let onInvokeAction: ((String, [RuntimeValue]) -> Void)?
    public let onSetState: ((String, RuntimeValue) -> Void)?
    public let ancestorScrollV: Bool
    public let ancestorScrollH: Bool
    public let parentFlexAxis: Axis?
    public let applyRootSafeArea: Bool

    @Environment(\.colorScheme) private var environmentColorScheme

    public init(
        node: RenderNode,
        client: RefinelDevClient,
        isRoot: Bool = false,
        applyPreviewOverrides: Bool = true,
        onInvokeAction: ((String, [RuntimeValue]) -> Void)? = nil,
        onSetState: ((String, RuntimeValue) -> Void)? = nil,
        ancestorScrollV: Bool = false,
        ancestorScrollH: Bool = false,
        parentFlexAxis: Axis? = nil,
        applyRootSafeArea: Bool = true
    ) {
        self.node = node
        self.client = client
        self.isRoot = isRoot
        self.applyPreviewOverrides = applyPreviewOverrides
        self.onInvokeAction = onInvokeAction
        self.onSetState = onSetState
        self.ancestorScrollV = ancestorScrollV
        self.ancestorScrollH = ancestorScrollH
        self.parentFlexAxis = parentFlexAxis
        self.applyRootSafeArea = applyRootSafeArea
    }

    private var activeColorScheme: ColorScheme {
        #if os(iOS)
        return environmentColorScheme
        #else
        return client.colorSchemeOverride.preferredColorScheme ?? environmentColorScheme
        #endif
    }

    public var resolvedProps: [String: ResolvedPropValue] {
        if applyPreviewOverrides {
            return client.effectiveProps(for: node)
        }
        var result: [String: ResolvedPropValue] = [:]
        for prop in node.props {
            result[prop.name] = prop.value
        }
        return result
    }

    public var body: some View {
        if node.kind == "for" {
            ForEach(RefinelRendererHelpers.filterLayoutChildren(node.children)) { child in
                renderStackItem(
                    child,
                    childScrollV: ancestorScrollV,
                    childScrollH: ancestorScrollH,
                    parentFlexAxis: parentFlexAxis
                )
            }
        } else if RefinelRendererHelpers.isOverlayKind(node.kind) || node.kind == "tab" || node.kind == "option" || node.kind == "disclosure-header" {
            EmptyView()
        } else if node.kind == "if" {
            let transition = RefinelRendererHelpers.resolveIfTransition(resolvedProps["transition"])
            if let activeChild = node.children.first {
                if let transition {
                    childRenderer(
                        for: activeChild,
                        isRoot: isRoot,
                        ancestorScrollV: ancestorScrollV,
                        ancestorScrollH: ancestorScrollH,
                        parentFlexAxis: parentFlexAxis
                    )
                    .id("\(node.id):\(node.activeBranch ?? true):\(activeChild.id)")
                    .zIndex(resolvedZIndex(for: activeChild))
                    .transition(transition)
                } else {
                    childRenderer(
                        for: activeChild,
                        isRoot: isRoot,
                        ancestorScrollV: ancestorScrollV,
                        ancestorScrollH: ancestorScrollH,
                        parentFlexAxis: parentFlexAxis
                    )
                    .zIndex(resolvedZIndex(for: activeChild))
                }
            }
        } else if case .bool(false) = resolvedProps["visible"] {
            EmptyView()
        } else {
            AnyView(
                renderedBody(props: resolvedProps)
                    .modifier(RefinelVisualEffectsModifier(props: resolvedProps))
                    .modifier(RefinelTransitionModifier(props: resolvedProps))
                    .modifier(RefinelAccessibilityModifier(props: resolvedProps))
                    .modifier(
                        RefinelIgnoresSafeAreaModifier(
                            edges: (isRoot && applyRootSafeArea)
                                ? RefinelRendererHelpers.resolveIgnoresSafeAreaEdges(resolvedProps["ignores-safe-area"])
                                : nil
                        )
                    )
                    .modifier(
                        RefinelInteractionTrackModifier(
                            nodeId: node.id,
                            tracksHover: node.tracksHover,
                            tracksPress: node.tracksPress,
                            tracksFocus: node.tracksFocus,
                            client: client
                        )
                    )
                    .modifier(
                        RefinelNodeMotion(
                            props: resolvedProps,
                            replayToken: client.animationReplayToken(for: node)
                        )
                    )
                    .background {
                        if isRoot {
                            RefinelSheetOverlayHost(
                                root: node,
                                client: client,
                                applyPreviewOverrides: applyPreviewOverrides,
                                onInvokeAction: onInvokeAction,
                                onSetState: onSetState
                            )
                        }
                    }
                    .overlay {
                        if isRoot {
                            RefinelDialogOverlayHost(
                                root: node,
                                client: client,
                                applyPreviewOverrides: applyPreviewOverrides,
                                onInvokeAction: onInvokeAction,
                                onSetState: onSetState
                            )
                        }
                    }
                    .background {
                        if isRoot {
                            RefinelAlertOverlayHost(
                                root: node,
                                client: client,
                                applyPreviewOverrides: applyPreviewOverrides,
                                onInvokeAction: onInvokeAction,
                                onSetState: onSetState
                            )
                        }
                    }
            )
            .layoutValue(key: RefinelFlexKey.self, value: resolvedFlexLayoutValue(props: resolvedProps))
        }
    }

    @ViewBuilder
    private func renderedBody(props: [String: ResolvedPropValue]) -> some View {
        switch node.kind {
        case "vstack", "hstack", "zstack", "box", "grid", "spacer", "text", "span", "button", "if", "for":
            renderedPrimaryBody(props: props)
        default:
            renderedControlBody(props: props)
        }
    }

    @ViewBuilder
    private func renderedPrimaryBody(props: [String: ResolvedPropValue]) -> some View {
        let effectiveKind: String = {
            if node.kind == "vstack" || node.kind == "hstack" {
                switch keywordValue(props["direction"])?.lowercased() {
                case "horizontal": return "hstack"
                case "vertical": return "vstack"
                default: break
                }
            }
            return node.kind
        }()
        switch effectiveKind {
        case "vstack":
            let visibleChildren = RefinelRendererHelpers.filterLayoutChildren(node.children)
            let alignment = horizontalAlignment(from: keywordValue(props["align"]))
            let spacing = numberValue(props["gap"]) ?? 0
            let justify = keywordValue(props["justify"])?.lowercased()
            let scrollAxis = scrollAxes(from: props["scroll"])
            let refreshAction = actionValue(props["on-refresh"])
            let hasFlex = stackHasFlexChildren(visibleChildren)
            let ifEntries = collectIfTransitionEntries(visibleChildren)
            let useLazy = !hasFlex && RefinelRendererHelpers.shouldUseLazyStack(
                stackKind: "vstack",
                scrollAxes: scrollAxis,
                wraps: false,
                ancestorScrollV: ancestorScrollV,
                ancestorScrollH: ancestorScrollH,
                children: visibleChildren,
                hasTransitionedIf: !ifEntries.isEmpty
            )
            let childScrollV = ancestorScrollV || (scrollAxis?.contains(.vertical) == true)
            let childScrollH = ancestorScrollH || (scrollAxis?.contains(.horizontal) == true)
            containerStyled(
                wrapInScrollViewIfNeeded(
                    Group {
                        if useLazy {
                            LazyVStack(alignment: alignment, spacing: spacing) {
                                stackChildren(
                                    children: visibleChildren,
                                    justify: justify,
                                    childScrollV: true,
                                    childScrollH: childScrollH,
                                    parentFlexAxis: nil
                                )
                            }
                        } else if hasFlex {
                            RefinelFlexStackLayout(
                                axis: .vertical,
                                spacing: spacing,
                                horizontalAlignment: alignment
                            ) {
                                stackChildren(
                                    children: visibleChildren,
                                    justify: justify,
                                    childScrollV: childScrollV,
                                    childScrollH: childScrollH,
                                    parentFlexAxis: .vertical
                                )
                            }
                        } else {
                            VStack(alignment: alignment, spacing: spacing) {
                                stackChildren(
                                    children: visibleChildren,
                                    justify: justify,
                                    childScrollV: childScrollV,
                                    childScrollH: childScrollH,
                                    parentFlexAxis: nil
                                )
                            }
                        }
                    }
                    .modifier(RefinelIfTransitionAnimationsModifier(entries: ifEntries)),
                    axes: scrollAxis,
                    onRefresh: refreshAction
                ),
                props: props,
                alignment: boxAlignment(from: keywordValue(props["align"]))
            )

        case "hstack":
            let visibleChildren = RefinelRendererHelpers.filterLayoutChildren(node.children)
            let alignKeyword = keywordValue(props["align"])
            let alignment = alignKeyword == nil ? VerticalAlignment.center : verticalAlignment(from: alignKeyword)
            let spacing = numberValue(props["gap"]) ?? 0
            let justify = keywordValue(props["justify"])?.lowercased()
            let scrollAxis = scrollAxes(from: props["scroll"])
            let refreshAction = actionValue(props["on-refresh"])
            let wraps = containerWrapEnabled(props["wrap"])
            let boxAlign = alignKeyword == nil ? Alignment.leading : boxAlignment(from: alignKeyword)
            let hasFlex = !wraps && stackHasFlexChildren(visibleChildren)
            let ifEntries = collectIfTransitionEntries(visibleChildren)
            let useLazy = !hasFlex && RefinelRendererHelpers.shouldUseLazyStack(
                stackKind: "hstack",
                scrollAxes: scrollAxis,
                wraps: wraps,
                ancestorScrollV: ancestorScrollV,
                ancestorScrollH: ancestorScrollH,
                children: visibleChildren,
                hasTransitionedIf: !ifEntries.isEmpty
            )
            let childScrollV = ancestorScrollV || (scrollAxis?.contains(.vertical) == true)
            let childScrollH = ancestorScrollH || (scrollAxis?.contains(.horizontal) == true)
            containerStyled(
                wrapInScrollViewIfNeeded(
                    Group {
                        if useLazy {
                            LazyHStack(alignment: alignment, spacing: spacing) {
                                stackChildren(
                                    children: visibleChildren,
                                    justify: justify,
                                    childScrollV: childScrollV,
                                    childScrollH: true,
                                    parentFlexAxis: nil
                                )
                            }
                        } else if wraps {
                            RefinelDevFlowLayout(spacing: spacing) {
                                ForEach(visibleChildren) { child in
                                    renderStackItem(
                                        child,
                                        childScrollV: childScrollV,
                                        childScrollH: childScrollH,
                                        parentFlexAxis: nil
                                    )
                                }
                            }
                        } else if hasFlex {
                            RefinelFlexStackLayout(
                                axis: .horizontal,
                                spacing: spacing,
                                verticalAlignment: alignment
                            ) {
                                stackChildren(
                                    children: visibleChildren,
                                    justify: justify,
                                    childScrollV: childScrollV,
                                    childScrollH: childScrollH,
                                    parentFlexAxis: .horizontal
                                )
                            }
                        } else {
                            HStack(alignment: alignment, spacing: spacing) {
                                stackChildren(
                                    children: visibleChildren,
                                    justify: justify,
                                    childScrollV: childScrollV,
                                    childScrollH: childScrollH,
                                    parentFlexAxis: nil
                                )
                            }
                        }
                    }
                    .modifier(RefinelIfTransitionAnimationsModifier(entries: ifEntries)),
                    axes: scrollAxis,
                    onRefresh: refreshAction
                ),
                props: props,
                alignment: boxAlign
            )

        case "box", "zstack":
            let visibleChildren = RefinelRendererHelpers.filterLayoutChildren(node.children)
            let alignment = boxAlignment(from: keywordValue(props["align"]))
            let scrollAxis = scrollAxes(from: props["scroll"])
            let refreshAction = actionValue(props["on-refresh"])
            let ifEntries = collectIfTransitionEntries(visibleChildren)
            let childScrollV = ancestorScrollV || (scrollAxis?.contains(.vertical) == true)
            let childScrollH = ancestorScrollH || (scrollAxis?.contains(.horizontal) == true)
            containerStyled(
                wrapInScrollViewIfNeeded(
                    ZStack(alignment: alignment) {
                        ForEach(visibleChildren) { child in
                            renderStackItem(
                                child,
                                childScrollV: childScrollV,
                                childScrollH: childScrollH,
                                parentFlexAxis: nil
                            )
                        }
                    }
                    .modifier(RefinelIfTransitionAnimationsModifier(entries: ifEntries)),
                    axes: scrollAxis,
                    onRefresh: refreshAction
                ),
                props: props,
                alignment: alignment
            )

        case "grid":
            let alignment = boxAlignment(from: keywordValue(props["align"]))
            let hAlign = horizontalAlignment(from: keywordValue(props["align"]))
            let baseGap = numberValue(props["gap"]) ?? 0
            let colGap = numberValue(props["column-gap"]) ?? baseGap
            let rowGap = numberValue(props["row-gap"]) ?? baseGap
            let cols = max(1, Int((numberValue(props["columns"]) ?? 2).rounded()))
            let scrollAxis = scrollAxes(from: props["scroll"])
            let refreshAction = actionValue(props["on-refresh"])
            let childScrollV = ancestorScrollV || (scrollAxis?.contains(.vertical) == true)
            let childScrollH = ancestorScrollH || (scrollAxis?.contains(.horizontal) == true)
            let gridColumns = Array(
                repeating: GridItem(.flexible(), spacing: colGap, alignment: alignment),
                count: cols
            )
            let flatChildren = flattenedGridChildren(node.children)
            containerStyled(
                wrapInScrollViewIfNeeded(
                    LazyVGrid(columns: gridColumns, alignment: hAlign, spacing: rowGap) {
                        ForEach(flatChildren) { child in
                            childRenderer(
                                for: child,
                                isRoot: false,
                                ancestorScrollV: childScrollV,
                                ancestorScrollH: childScrollH
                            )
                            .frame(maxWidth: .infinity, alignment: alignment)
                            .zIndex(resolvedZIndex(for: child))
                        }
                    },
                    axes: scrollAxis,
                    onRefresh: refreshAction
                ),
                props: props,
                alignment: alignment,
                defaultFillWidth: true
            )

        case "spacer":
            let widthVal = numberValue(props["width"])
            let heightVal = numberValue(props["height"])
            Spacer(minLength: 0)
                .frame(width: widthVal, height: heightVal)
                .refinelSizeConstraints(
                    minWidth: isRoot ? nil : numberValue(props["min-width"]),
                    maxWidth: isRoot ? nil : numberValue(props["max-width"]),
                    minHeight: isRoot ? nil : numberValue(props["min-height"]),
                    maxHeight: isRoot ? nil : numberValue(props["max-height"]),
                    minWidthPercent: isRoot ? nil : percentValue(props["min-width"]),
                    maxWidthPercent: isRoot ? nil : percentValue(props["max-width"]),
                    minHeightPercent: isRoot ? nil : percentValue(props["min-height"]),
                    maxHeightPercent: isRoot ? nil : percentValue(props["max-height"])
                )
                .id(node.id)

        case "text":
            let rawTextValue = stringValue(props["value"]) ?? ""
            let textValue = RefinelRendererHelpers.applyTextTransform(rawTextValue, props: props)
            let iconData = iconDataValue(props["icon"])
            let size = numberValue(props["size"]) ?? 16
            let font = RefinelTypography.resolveFont(
                fontProp: props["font"],
                size: size,
                weightKeyword: keywordValue(props["weight"]),
                defaultWeight: "regular"
            )
            let fgColor = colorValue(props["color"])
            let alignKeyword = keywordValue(props["align"])
            let paddingVal = numberValue(props["padding"])
            let marginVal = numberValue(props["margin"])
            let widthVal = numberValue(props["width"])
            let heightVal = numberValue(props["height"])
            let widthPercentVal = isRoot ? nil : percentValue(props["width"])
            let heightPercentVal = isRoot ? nil : percentValue(props["height"])
            let shadowVal = numberValue(props["shadow"])
            let wrap = RefinelTextWrap.resolve(props["wrap"])
            let maxLinesVal = numberValue(props["max-lines"]).map { max(1, Int($0)) }
            let lineHeightVal = resolvedLineHeight(props["line-height"], fontSize: size)
            let letterSpacingVal = numberValue(props["letter-spacing"])
            let underlineVal = boolValue(props["underline"]) ?? false
            let strikethroughVal = boolValue(props["strikethrough"]) ?? false
            let isItalic = boolValue(props["italic"]) ?? false
            let isTabularNums = boolValue(props["tabular-nums"]) ?? false
            let hasSpans = !node.children.isEmpty

            let baseText = Group {
                if hasSpans {
                    let attrText = buildRichAttributedString(
                        parentProps: props,
                        children: node.children,
                        baseText: textValue,
                        parentSize: size,
                        parentFg: fgColor ?? Color.primary
                    )
                    if let iconData {
                        HStack(spacing: 6) {
                            RefinelVectorIcon(icon: iconData, size: size, color: fgColor ?? Color.primary)
                            Text(attrText)
                                .font(font)
                                .multilineTextAlignment(alignKeyword.map(textAlignment(from:)) ?? .leading)
                        }
                        .foregroundStyle(fgColor ?? Color.primary)
                    } else {
                        Text(attrText)
                            .font(font)
                            .foregroundStyle(fgColor ?? Color.primary)
                            .multilineTextAlignment(alignKeyword.map(textAlignment(from:)) ?? .leading)
                    }
                } else if let iconData {
                    if textValue.isEmpty {
                        RefinelVectorIcon(icon: iconData, size: size, color: fgColor ?? Color.primary)
                    } else {
                        HStack(spacing: 6) {
                            RefinelVectorIcon(icon: iconData, size: size, color: fgColor ?? Color.primary)
                            if let alignKeyword {
                                Text(textValue)
                                    .font(font)
                                    .multilineTextAlignment(textAlignment(from: alignKeyword))
                            } else {
                                Text(textValue)
                                    .font(font)
                            }
                        }
                        .foregroundStyle(fgColor ?? Color.primary)
                    }
                } else if let alignKeyword {
                    Text(textValue)
                        .font(font)
                        .foregroundStyle(fgColor ?? Color.primary)
                        .multilineTextAlignment(textAlignment(from: alignKeyword))
                } else {
                    Text(textValue)
                        .font(font)
                        .foregroundStyle(fgColor ?? Color.primary)
                }
            }
            .italic(isItalic)
            .modifier(RefinelTabularNumsModifier(enabled: isTabularNums))
            .tracking(letterSpacingVal ?? 0)
            .underline(underlineVal)
            .strikethrough(strikethroughVal)
            .lineSpacing(lineHeightVal.map { max(0, $0 - size * 1.2) } ?? 0)

            let wrappedText = Group {
                if let maxLinesVal {
                    baseText
                        .lineLimit(maxLinesVal)
                        .truncationMode(.tail)
                } else {
                    baseText.modifier(RefinelTextWrapModifier(wrap: wrap))
                }
            }

            let gesturedText = applyHostGestures(
                optionalLeafBox(
                    wrappedText,
                    padding: paddingVal,
                    margin: marginVal,
                    width: widthVal,
                    height: heightVal,
                    widthPercent: widthPercentVal,
                    heightPercent: heightPercentVal,
                    shadow: shadowVal,
                    isRoot: isRoot,
                    nodeId: node.id,
                    props: props
                ),
                props: props,
                sourceID: node.sourceId ?? node.id
            )
            gesturedText

        case "span":
            EmptyView()

        case "button":
            let sourceID = node.sourceId ?? node.id
            let labelText = RefinelRendererHelpers.applyTextTransform(stringValue(props["label"]) ?? "", props: props)
            let iconData = iconDataValue(props["icon"])
            let disabled = boolValue(props["disabled"]) ?? false
            let size = numberValue(props["size"]) ?? 16
            let font = RefinelTypography.resolveFont(
                fontProp: props["font"],
                size: size,
                weightKeyword: keywordValue(props["weight"]),
                defaultWeight: "medium"
            )
            let fgColor = colorValue(props["color"])
            let paddingVal = numberValue(props["padding"])
            let marginVal = numberValue(props["margin"])
            let widthVal = numberValue(props["width"])
            let heightVal = numberValue(props["height"])
            let widthPercentVal = isRoot ? nil : percentValue(props["width"])
            let heightPercentVal = isRoot ? nil : percentValue(props["height"])
            let bgColor = colorValue(props["bg"])
            let radiusVal = numberValue(props["radius"]) ?? 0
            let borderVal = numberValue(props["border"])
            let borderColor = colorValue(props["border-color"])
            let shadowVal = numberValue(props["shadow"])
            let action = actionValue(props["on-tap"])

            Button {
                guard !disabled else { return }
                if let action {
                    triggerAction(action.name, args: action.args)
                }
                if client.hasAnimationTrigger(event: "tap", sourceId: sourceID) {
                    triggerAnimationEvent(event: "tap", sourceId: sourceID)
                }
            } label: {
                if !node.children.isEmpty {
                    containerStyled(
                        HStack(spacing: 0) {
                            ForEach(RefinelRendererHelpers.filterLayoutChildren(node.children)) { child in
                                renderStackItem(
                                    child,
                                    childScrollV: ancestorScrollV,
                                    childScrollH: ancestorScrollH,
                                    parentFlexAxis: nil
                                )
                            }
                        },
                        props: props,
                        alignment: .center
                    )
                } else {
                    buttonLabelView(
                        labelText: labelText,
                        iconData: iconData,
                        iconSize: size,
                        font: font,
                        fgColor: fgColor,
                        padding: paddingVal,
                        margin: marginVal,
                        width: widthVal,
                        height: heightVal,
                        widthPercent: widthPercentVal,
                        heightPercent: heightPercentVal,
                        bgColor: bgColor,
                        radius: radiusVal,
                        borderWidth: borderVal,
                        borderColor: borderColor,
                        shadow: shadowVal,
                        props: props
                    )
                }
            }
            .buttonStyle(.plain)
            .disabled(disabled)
            .opacity(disabled ? 0.5 : 1.0)
            .id(node.id)
            .padding(RefinelRendererHelpers.resolvedMarginEdges(props).edgeInsets)

        case "if":
            if let activeChild = node.children.first {
                childRenderer(
                    for: activeChild,
                    isRoot: isRoot,
                    ancestorScrollV: ancestorScrollV,
                    ancestorScrollH: ancestorScrollH,
                    parentFlexAxis: parentFlexAxis
                )
                .zIndex(resolvedZIndex(for: activeChild))
            }

        case "for":
            ForEach(RefinelRendererHelpers.filterLayoutChildren(node.children)) { child in
                renderStackItem(
                    child,
                    childScrollV: ancestorScrollV,
                    childScrollH: ancestorScrollH,
                    parentFlexAxis: parentFlexAxis
                )
            }

        default:
            EmptyView()
        }
    }

    @ViewBuilder
    private func renderedControlBody(props: [String: ResolvedPropValue]) -> some View {
        switch node.kind {
        case "text-field":
            let sourceID = node.sourceId ?? node.id
            let placeholder = stringValue(props["placeholder"]) ?? ""
            let bound = stateBindValue(props["bind"])
            let size = numberValue(props["size"]) ?? 16
            let font = RefinelTypography.resolveFont(
                fontProp: props["font"],
                size: size,
                weightKeyword: keywordValue(props["weight"]),
                defaultWeight: "regular"
            )
            let fgColor = colorValue(props["color"])
            let alignKeyword = keywordValue(props["align"])
            let widthVal = numberValue(props["width"])
            let heightVal = numberValue(props["height"])
            let widthPercentVal = isRoot ? nil : percentValue(props["width"])
            let heightPercentVal = isRoot ? nil : percentValue(props["height"])
            let bgColor = colorValue(props["bg"])
            let radiusVal = numberValue(props["radius"])
            let borderVal = numberValue(props["border"])
            let borderColor = colorValue(props["border-color"])
            let shadowVal = numberValue(props["shadow"])
            let submitAction = actionValue(props["on-submit"])
            let changeAction = actionValue(props["on-change"])
            let hasSubmitTrigger = client.hasAnimationTrigger(event: "submit", sourceId: sourceID)
            let submitHandler: (() -> Void)? = (submitAction != nil || hasSubmitTrigger)
                ? {
                    if let action = submitAction {
                        triggerAction(action.name, args: action.args)
                    }
                    if hasSubmitTrigger {
                        triggerAnimationEvent(event: "submit", sourceId: sourceID)
                    }
                }
                : nil

            let disabled = boolValue(props["disabled"]) ?? false
            let isItalic = boolValue(props["italic"]) ?? false
            let isTabularNums = boolValue(props["tabular-nums"]) ?? false
            let submitLabel = RefinelRendererHelpers.resolveSubmitLabel(props["ime-action"])
            let maxLength = RefinelRendererHelpers.resolvedMaxLength(props["max-length"])
            let padInsets = RefinelRendererHelpers.resolvedPaddingEdges(props, defaultH: 12, defaultV: 10)
            let marginInsets = RefinelRendererHelpers.resolvedMarginEdges(props)

            let fill = RefinelRendererHelpers.resolvedAxisFill(
                props: props,
                isRoot: isRoot,
                parentFlexAxis: parentFlexAxis
            )
            let effectiveWidthVal = fill.flexFillW ? nil : widthVal
            let effectiveHeightVal = fill.flexFillH ? nil : heightVal
            let effectiveWidthPercentVal = fill.flexFillW ? nil : widthPercentVal
            let effectiveHeightPercentVal = fill.flexFillH ? nil : heightPercentVal

            RefinelTextFieldView(
                placeholder: placeholder,
                stateName: bound?.stateName,
                externalValue: bound?.value ?? "",
                font: font,
                fgColor: fgColor,
                align: alignKeyword.map { textAlignment(from: $0) },
                paddingInsets: padInsets.edgeInsets,
                marginInsets: marginInsets.edgeInsets,
                width: effectiveWidthVal,
                height: effectiveHeightVal,
                widthPercent: effectiveWidthPercentVal,
                heightPercent: effectiveHeightPercentVal,
                widthFill: fill.widthFill,
                heightFill: fill.heightFill,
                bgColor: bgColor,
                radius: radiusVal,
                borderWidth: borderVal,
                borderColor: borderColor,
                shadow: shadowVal,
                isRoot: isRoot,
                disabled: disabled,
                isItalic: isItalic,
                isTabularNums: isTabularNums,
                submitLabel: submitLabel,
                maxLength: maxLength,
                keyboardTypeProp: props["keyboard-type"],
                props: props,
                colorScheme: activeColorScheme,
                onSetState: { name, value in
                    triggerSetState(name: name, value: value)
                    if let action = changeAction {
                        triggerAction(action.name, args: action.args)
                    }
                },
                onSubmit: submitHandler
            )
            .id(node.id)

        case "image":
            let srcStr: String = {
                switch props["src"] {
                case .asset(_, let path): return path
                case .string(let s): return s
                default: return ""
                }
            }()
            let altStr = stringValue(props["alt"])
            let fill = RefinelRendererHelpers.resolvedAxisFill(
                props: props,
                isRoot: isRoot,
                parentFlexAxis: parentFlexAxis
            )
            let explicitW = fill.flexFillW ? nil : numberValue(props["width"])
            let explicitH = fill.flexFillH ? nil : numberValue(props["height"])
            let widthPercentVal = (isRoot || fill.flexFillW) ? nil : percentValue(props["width"])
            let heightPercentVal = (isRoot || fill.flexFillH) ? nil : percentValue(props["height"])
            let widthFill = fill.widthFill
            let heightFill = fill.heightFill
            let aspectRatioVal = positiveNumberValue(props["aspect-ratio"])
            let hasW = explicitW != nil || widthPercentVal != nil || widthFill
            let hasH = explicitH != nil || heightPercentVal != nil || heightFill
            let widthVal: CGFloat? = (isRoot || hasW || (aspectRatioVal != nil && hasH)) ? explicitW : 200
            let heightVal: CGFloat? = (isRoot || hasH || aspectRatioVal != nil) ? explicitH : 140
            let radiusVal = numberValue(props["radius"]) ?? 0
            let fitKw = keywordValue(props["fit"]) ?? "cover"
            let bgColor = colorValue(props["bg"])
            let borderColor = colorValue(props["border-color"]) ?? Color.primary
            let marginInsets = RefinelRendererHelpers.resolvedMarginEdges(props)
            let imageURL: URL? = {
                if srcStr.hasPrefix("http://") || srcStr.hasPrefix("https://") {
                    return URL(string: srcStr)
                }
                let base = client.wsURL.absoluteString
                    .replacingOccurrences(of: "ws://", with: "http://")
                    .replacingOccurrences(of: "wss://", with: "https://")
                    .replacingOccurrences(of: "/ws", with: "")
                return URL(string: "\(base)/assets/\(srcStr)")
            }()
            let imageContent = AsyncImage(url: imageURL) { phase in
                if let img = phase.image {
                    switch fitKw {
                    case "contain":
                        img.resizable().scaledToFit()
                    case "fill":
                        img.resizable()
                    default:
                        img.resizable().scaledToFill()
                    }
                } else {
                    ZStack {
                        (bgColor ?? Color.secondary.opacity(0.12))
                        Image(systemName: "photo")
                            .foregroundStyle(.secondary)
                    }
                }
            }
            let sizedImage = Group {
                if let ratio = aspectRatioVal {
                    Color.clear
                        .aspectRatio(ratio, contentMode: .fit)
                        .overlay(imageContent)
                        .clipped()
                } else {
                    imageContent
                }
            }
            let imageCorners = resolvedCornerRadii(props, defaultRadius: radiusVal)
            let imageBorders = resolvedEdgeBorders(props)
            let imageBorderStyle = RefinelRendererHelpers.resolveBorderStyle(props["border-style"])
            let framedImage = Group {
                if isRoot {
                    sizedImage.frame(maxWidth: .infinity, maxHeight: .infinity)
                } else if widthVal != nil || heightVal != nil {
                    sizedImage.frame(width: widthVal, height: heightVal)
                } else {
                    sizedImage
                }
            }
            .refinelPercentSize(
                widthPercent: widthPercentVal,
                heightPercent: heightPercentVal
            )
            .refinelSizeConstraints(
                minWidth: isRoot ? nil : numberValue(props["min-width"]),
                maxWidth: isRoot ? nil : numberValue(props["max-width"]),
                minHeight: isRoot ? nil : numberValue(props["min-height"]),
                maxHeight: isRoot ? nil : numberValue(props["max-height"]),
                minWidthPercent: isRoot ? nil : percentValue(props["min-width"]),
                maxWidthPercent: isRoot ? nil : percentValue(props["max-width"]),
                minHeightPercent: isRoot ? nil : percentValue(props["min-height"]),
                maxHeightPercent: isRoot ? nil : percentValue(props["max-height"]),
                widthFill: widthFill,
                heightFill: heightFill,
                aspectRatio: nil
            )
            .clipped()
            .clipShape(imageCorners.shape)
            .modifier(RefinelShadowModifier(props: props, colorScheme: activeColorScheme, corners: imageCorners))
            let borderedImage = framedImage.modifier(
                RefinelEdgeBorderModifier(
                    borders: imageBorders,
                    color: borderColor,
                    style: imageBorderStyle,
                    corners: imageCorners
                )
            )
            let labeledImage = Group {
                if let altStr, !altStr.isEmpty {
                    borderedImage.accessibilityLabel(altStr)
                } else {
                    borderedImage
                }
            }
            applyHostGestures(
                labeledImage,
                props: props,
                sourceID: node.sourceId ?? node.id
            )
            .id(node.id)
            .padding(marginInsets.edgeInsets)

        case "icon":
            let iconData = iconDataValue(props["icon"]) ?? RefinelIconData(name: "circle")
            let size = numberValue(props["size"]) ?? 24
            let fgColor = colorValue(props["color"]) ?? Color.primary
            let iconView = RefinelVectorIcon(icon: iconData, size: size, color: fgColor)
            let boxedIcon = optionalLeafBox(
                iconView,
                padding: numberValue(props["padding"]),
                margin: numberValue(props["margin"]),
                width: numberValue(props["width"]),
                height: numberValue(props["height"]),
                widthPercent: isRoot ? nil : percentValue(props["width"]),
                heightPercent: isRoot ? nil : percentValue(props["height"]),
                shadow: numberValue(props["shadow"]),
                isRoot: isRoot,
                nodeId: node.id,
                props: props
            )
            applyHostGestures(
                boxedIcon,
                props: props,
                sourceID: node.sourceId ?? node.id
            )

        case "toggle":
            let label = stringValue(props["label"]) ?? ""
            let bound = stateBindValue(props["bind"])
            let checked = bound?.value == "true"
            let disabled = boolValue(props["disabled"]) ?? false
            let accent = colorValue(props["accent"]) ?? .accentColor
            let changeAction = actionValue(props["on-change"])
            let size = numberValue(props["size"]) ?? 16
            let font = RefinelTypography.resolveFont(
                fontProp: props["font"],
                size: size,
                weightKeyword: keywordValue(props["weight"]),
                defaultWeight: "regular"
            )
            let fg = colorValue(props["color"]) ?? Color.primary
            let labelChildren = RefinelRendererHelpers.filterLayoutChildren(node.children)
            optionalLeafBox(
                Toggle(isOn: Binding(
                    get: { checked },
                    set: { next in
                        guard !disabled else { return }
                        if let name = bound?.stateName {
                            triggerSetState(name: name, value: .bool(next))
                        }
                        if let action = changeAction {
                            triggerAction(action.name, args: action.args)
                        }
                    }
                )) {
                    if !labelChildren.isEmpty {
                        renderInlineChildren(labelChildren, spacing: 0)
                    } else {
                        Text(label)
                            .font(font)
                            .foregroundStyle(fg)
                    }
                }
                .toggleStyle(.switch)
                .tint(accent)
                .disabled(disabled)
                .opacity(disabled ? 0.5 : 1.0),
                padding: numberValue(props["padding"]),
                margin: numberValue(props["margin"]),
                width: numberValue(props["width"]),
                height: numberValue(props["height"]),
                widthPercent: isRoot ? nil : percentValue(props["width"]),
                heightPercent: isRoot ? nil : percentValue(props["height"]),
                shadow: numberValue(props["shadow"]),
                isRoot: isRoot,
                nodeId: node.id,
                props: props
            )

        case "checkbox":
            let label = stringValue(props["label"]) ?? ""
            let bound = stateBindValue(props["bind"])
            let checked = bound?.value == "true"
            let disabled = boolValue(props["disabled"]) ?? false
            let accent = colorValue(props["accent"]) ?? .accentColor
            let fg = colorValue(props["color"]) ?? .primary
            let size = numberValue(props["size"]) ?? 16
            let font = RefinelTypography.resolveFont(
                fontProp: props["font"],
                size: size,
                weightKeyword: keywordValue(props["weight"]),
                defaultWeight: "regular"
            )
            let changeAction = actionValue(props["on-change"])
            let labelChildren = RefinelRendererHelpers.filterLayoutChildren(node.children)
            let checkboxLabel = Group {
                if !labelChildren.isEmpty {
                    renderInlineChildren(labelChildren, spacing: 0)
                } else if !label.isEmpty {
                    Text(label)
                        .font(font)
                        .foregroundStyle(fg)
                }
            }
            #if os(macOS)
            let checkboxControl = Toggle(isOn: Binding(
                get: { checked },
                set: { next in
                    guard !disabled else { return }
                    if let name = bound?.stateName {
                        triggerSetState(name: name, value: .bool(next))
                    }
                    if let action = changeAction {
                        triggerAction(action.name, args: action.args)
                    }
                }
            )) {
                checkboxLabel
            }
            .toggleStyle(.checkbox)
            .tint(accent)
            .disabled(disabled)
            .opacity(disabled ? 0.5 : 1.0)
            #else
            let checkboxControl = Button {
                guard !disabled else { return }
                if let name = bound?.stateName {
                    triggerSetState(name: name, value: .bool(!checked))
                }
                if let action = changeAction {
                    triggerAction(action.name, args: action.args)
                }
            } label: {
                HStack(spacing: 8) {
                    Image(systemName: checked ? "checkmark.square.fill" : "square")
                        .foregroundStyle(checked ? accent : .secondary)
                    checkboxLabel
                }
            }
            .buttonStyle(.plain)
            .disabled(disabled)
            .opacity(disabled ? 0.5 : 1.0)
            .accessibilityAddTraits(checked ? [.isButton, .isSelected] : .isButton)
            #endif
            optionalLeafBox(
                checkboxControl,
                padding: numberValue(props["padding"]),
                margin: numberValue(props["margin"]),
                width: numberValue(props["width"]),
                height: numberValue(props["height"]),
                widthPercent: isRoot ? nil : percentValue(props["width"]),
                heightPercent: isRoot ? nil : percentValue(props["height"]),
                shadow: numberValue(props["shadow"]),
                isRoot: isRoot,
                nodeId: node.id,
                props: props
            )

        case "slider":
            let bound = stateBindValue(props["bind"])
            let minVal = Double(numberValue(props["min"]) ?? 0)
            let maxVal = max(minVal + 0.001, Double(numberValue(props["max"]) ?? 100))
            let stepVal = Double(numberValue(props["step"]) ?? 0)
            let disabled = boolValue(props["disabled"]) ?? false
            let curVal = min(max(Double(bound?.value ?? "") ?? minVal, minVal), maxVal)
            let accent = colorValue(props["accent"]) ?? colorValue(props["color"]) ?? .accentColor
            let changeAction = actionValue(props["on-change"])
            let isInt = isIntBoundState(bound?.stateName)
            let sliderBinding = Binding<Double>(
                get: { curVal },
                set: { next in
                    if let name = bound?.stateName {
                        triggerSetState(
                            name: name,
                            value: isInt ? .int(Int64(next.rounded())) : .float(next)
                        )
                    }
                    if let action = changeAction {
                        triggerAction(action.name, args: action.args)
                    }
                }
            )
            let sliderView = Group {
                if stepVal > 0 {
                    Slider(value: sliderBinding, in: minVal...maxVal, step: stepVal)
                } else {
                    Slider(value: sliderBinding, in: minVal...maxVal)
                }
            }
            .tint(accent)
            .disabled(disabled)
            .opacity(disabled ? 0.5 : 1.0)
            optionalLeafBox(
                sliderView,
                padding: numberValue(props["padding"]),
                margin: numberValue(props["margin"]),
                width: numberValue(props["width"]),
                height: numberValue(props["height"]),
                widthPercent: isRoot ? nil : percentValue(props["width"]),
                heightPercent: isRoot ? nil : percentValue(props["height"]),
                shadow: numberValue(props["shadow"]),
                isRoot: isRoot,
                nodeId: node.id,
                props: props
            )

        case "select":
            let bound = stateBindValue(props["bind"])
            let options: [String] = {
                if case .stringList(let list) = props["options"] { return list }
                return []
            }()
            let optionNodes = RefinelRendererHelpers.resolveOptionNodes(node)
            let hasRich = !optionNodes.isEmpty && RefinelRendererHelpers.hasRichOptions(
                optionNodes,
                effectiveProps: { resolvedProps(for: $0) }
            )
            let placeholder = stringValue(props["placeholder"]) ?? "Select"
            let disabled = boolValue(props["disabled"]) ?? false
            let accent = colorValue(props["accent"]) ?? .accentColor
            let changeAction = actionValue(props["on-change"])
            let currentVal = bound?.value ?? ""
            let disabledValues: Set<String> = Set(optionNodes.compactMap { optNode in
                let oProps = resolvedProps(for: optNode)
                guard boolValue(oProps["disabled"]) == true else { return nil }
                return stringValue(oProps["value"]) ?? ""
            })
            let selectView = Group {
                if hasRich {
                    let activeOption = optionNodes.first { optNode in
                        stringValue(resolvedProps(for: optNode)["value"]) == currentVal
                    }
                    Menu {
                        ForEach(optionNodes) { optNode in
                            let oProps = resolvedProps(for: optNode)
                            let optVal = stringValue(oProps["value"]) ?? ""
                            let optLabel = RefinelRendererHelpers.applyTextTransform(
                                stringValue(oProps["label"]) ?? "",
                                props: oProps,
                                fallbackProps: props
                            )
                            let optIconData = iconDataValue(oProps["icon"])
                            let optDisabled = boolValue(oProps["disabled"]) ?? false
                            let optChildren = RefinelRendererHelpers.filterLayoutChildren(optNode.children)
                            Button {
                                guard !disabled, !optDisabled else { return }
                                if let name = bound?.stateName {
                                    triggerSetState(name: name, value: .string(optVal))
                                }
                                if let action = changeAction {
                                    triggerAction(action.name, args: action.args)
                                }
                            } label: {
                                if !optChildren.isEmpty {
                                    renderInlineChildren(optChildren, spacing: 4)
                                } else if let optIconData {
                                    let display = optLabel.isEmpty ? optVal : optLabel
                                    if !optIconData.shapes.isEmpty {
                                        Label {
                                            Text(display)
                                        } icon: {
                                            RefinelVectorIcon(icon: optIconData, size: 16, color: .primary)
                                        }
                                    } else {
                                        Label(display, systemImage: RefinelIcons.sfSymbolName(for: optIconData.name))
                                    }
                                } else {
                                    Text(optLabel.isEmpty ? optVal : optLabel)
                                }
                            }
                            .disabled(optDisabled)
                        }
                    } label: {
                        HStack(spacing: 6) {
                            if let activeOption {
                                let aProps = resolvedProps(for: activeOption)
                                let aLabel = RefinelRendererHelpers.applyTextTransform(
                                    stringValue(aProps["label"]) ?? "",
                                    props: aProps,
                                    fallbackProps: props
                                )
                                let aIconData = iconDataValue(aProps["icon"])
                                let aVal = stringValue(aProps["value"]) ?? ""
                                let aChildren = RefinelRendererHelpers.filterLayoutChildren(activeOption.children)
                                if !aChildren.isEmpty {
                                    renderInlineChildren(aChildren, spacing: 4)
                                } else if let aIconData {
                                    let display = aLabel.isEmpty ? aVal : aLabel
                                    if !aIconData.shapes.isEmpty {
                                        Label {
                                            Text(display)
                                        } icon: {
                                            RefinelVectorIcon(icon: aIconData, size: 16, color: .primary)
                                        }
                                    } else {
                                        Label(display, systemImage: RefinelIcons.sfSymbolName(for: aIconData.name))
                                    }
                                } else {
                                    Text(aLabel.isEmpty ? aVal : aLabel)
                                }
                            } else {
                                Text(currentVal.isEmpty ? placeholder : currentVal)
                                    .foregroundStyle(.secondary)
                            }
                            Image(systemName: "chevron.up.chevron.down")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                        }
                    }
                } else {
                    Picker("", selection: Binding(
                        get: { currentVal },
                        set: { next in
                            guard !disabled, !disabledValues.contains(next) else { return }
                            if let name = bound?.stateName {
                                triggerSetState(name: name, value: .string(next))
                            }
                            if let action = changeAction {
                                triggerAction(action.name, args: action.args)
                            }
                        }
                    )) {
                        if !optionNodes.isEmpty {
                            let optionVals = optionNodes.map { stringValue(resolvedProps(for: $0)["value"]) ?? "" }
                            if currentVal.isEmpty && !optionVals.contains("") {
                                Text(placeholder).tag("")
                            }
                            ForEach(optionNodes) { optNode in
                                let oProps = resolvedProps(for: optNode)
                                let optVal = stringValue(oProps["value"]) ?? ""
                                let optLabel = RefinelRendererHelpers.applyTextTransform(
                                    stringValue(oProps["label"]) ?? "",
                                    props: oProps,
                                    fallbackProps: props
                                )
                                let optIconData = iconDataValue(oProps["icon"])
                                let optDisabled = boolValue(oProps["disabled"]) ?? false
                                let display = optLabel.isEmpty ? optVal : optLabel
                                Group {
                                    if let optIconData {
                                        if !optIconData.shapes.isEmpty {
                                            Label {
                                                Text(display)
                                            } icon: {
                                                RefinelVectorIcon(icon: optIconData, size: 16, color: .primary)
                                            }
                                        } else {
                                            Label(display, systemImage: RefinelIcons.sfSymbolName(for: optIconData.name))
                                        }
                                    } else {
                                        Text(display)
                                    }
                                }
                                .tag(optVal)
                                .disabled(optDisabled)
                            }
                        } else {
                            if currentVal.isEmpty && !options.contains("") {
                                Text(placeholder).tag("")
                            }
                            ForEach(options, id: \.self) { opt in
                                Text(opt).tag(opt)
                            }
                        }
                    }
                    .pickerStyle(.menu)
                }
            }
            .tint(accent)
            .disabled(disabled)
            .opacity(disabled ? 0.5 : 1.0)
            optionalLeafBox(
                selectView,
                padding: numberValue(props["padding"]),
                margin: numberValue(props["margin"]),
                width: numberValue(props["width"]),
                height: numberValue(props["height"]),
                widthPercent: isRoot ? nil : percentValue(props["width"]),
                heightPercent: isRoot ? nil : percentValue(props["height"]),
                shadow: numberValue(props["shadow"]),
                isRoot: isRoot,
                nodeId: node.id,
                props: props
            )

        case "date-picker":
            let bound = stateBindValue(props["bind"])
            let disabled = boolValue(props["disabled"]) ?? false
            let accent = colorValue(props["accent"]) ?? .accentColor
            let changeAction = actionValue(props["on-change"])
            let minDate = RefinelRendererHelpers.parseISODate(stringValue(props["min"]))
            let maxDate = RefinelRendererHelpers.parseISODate(stringValue(props["max"]))
            let dateBinding = Binding<Date>(
                get: {
                    RefinelRendererHelpers.parseISODate(bound?.value) ?? Date()
                },
                set: { next in
                    let formatted = RefinelRendererHelpers.formatISODate(next)
                    if let name = bound?.stateName {
                        triggerSetState(name: name, value: .string(formatted))
                    }
                    if let action = changeAction {
                        triggerAction(action.name, args: action.args)
                    }
                }
            )
            let picker = Group {
                if let minDate, let maxDate, minDate <= maxDate {
                    DatePicker("", selection: dateBinding, in: minDate...maxDate, displayedComponents: .date)
                } else if let minDate {
                    DatePicker("", selection: dateBinding, in: minDate..., displayedComponents: .date)
                } else if let maxDate {
                    DatePicker("", selection: dateBinding, in: ...maxDate, displayedComponents: .date)
                } else {
                    DatePicker("", selection: dateBinding, displayedComponents: .date)
                }
            }
            .labelsHidden()
            .tint(accent)
            .disabled(disabled)
            .opacity(disabled ? 0.5 : 1.0)
            optionalLeafBox(
                picker,
                padding: numberValue(props["padding"]),
                margin: numberValue(props["margin"]),
                width: numberValue(props["width"]),
                height: numberValue(props["height"]),
                widthPercent: isRoot ? nil : percentValue(props["width"]),
                heightPercent: isRoot ? nil : percentValue(props["height"]),
                shadow: numberValue(props["shadow"]),
                isRoot: isRoot,
                nodeId: node.id,
                props: props
            )

        case "text-area":
            let bound = stateBindValue(props["bind"])
            let placeholder = stringValue(props["placeholder"]) ?? ""
            let disabled = boolValue(props["disabled"]) ?? false
            let isItalic = boolValue(props["italic"]) ?? false
            let isTabularNums = boolValue(props["tabular-nums"]) ?? false
            let rows = Double(numberValue(props["rows"]) ?? 4)
            let size = numberValue(props["size"]) ?? 16
            let font = RefinelTypography.resolveFont(
                fontProp: props["font"],
                size: size,
                weightKeyword: keywordValue(props["weight"]),
                defaultWeight: "regular"
            )
            let fg = colorValue(props["color"]) ?? Color.primary
            let corners = resolvedCornerRadii(props, defaultRadius: 8)
            let borders = resolvedEdgeBorders(props)
            let borderColor = colorValue(props["border-color"]) ?? Color.primary
            let borderStyle = RefinelRendererHelpers.resolveBorderStyle(props["border-style"])
            let changeAction = actionValue(props["on-change"])
            let marginInsets = RefinelRendererHelpers.resolvedMarginEdges(props)
            let maxLength = RefinelRendererHelpers.resolvedMaxLength(props["max-length"])
            let fill = RefinelRendererHelpers.resolvedAxisFill(
                props: props,
                isRoot: isRoot,
                parentFlexAxis: parentFlexAxis
            )

            RefinelTextAreaView(
                stateName: bound?.stateName,
                externalValue: bound?.value ?? "",
                placeholder: placeholder,
                disabled: disabled,
                isItalic: isItalic,
                isTabularNums: isTabularNums,
                rows: rows,
                font: font,
                fgColor: fg,
                bgProp: props["bg"],
                corners: corners,
                borders: borders,
                borderColor: borderColor,
                borderStyle: borderStyle,
                props: props,
                colorScheme: activeColorScheme,
                marginInsets: marginInsets.edgeInsets,
                maxLength: maxLength,
                keyboardTypeProp: props["keyboard-type"],
                widthFill: fill.widthFill,
                heightFill: fill.heightFill,
                onSetState: { name, value in
                    triggerSetState(name: name, value: value)
                    if let action = changeAction {
                        triggerAction(action.name, args: action.args)
                    }
                }
            )
            .id(node.id)

        case "password-field":
            let bound = stateBindValue(props["bind"])
            let placeholder = stringValue(props["placeholder"]) ?? ""
            let disabled = boolValue(props["disabled"]) ?? false
            let isItalic = boolValue(props["italic"]) ?? false
            let isTabularNums = boolValue(props["tabular-nums"]) ?? false
            let submitLabel = RefinelRendererHelpers.resolveSubmitLabel(props["ime-action"])
            let size = numberValue(props["size"]) ?? 16
            let font = RefinelTypography.resolveFont(
                fontProp: props["font"],
                size: size,
                weightKeyword: keywordValue(props["weight"]),
                defaultWeight: "regular"
            )
            let fg = colorValue(props["color"]) ?? Color.primary
            let corners = resolvedCornerRadii(props, defaultRadius: 8)
            let borders = resolvedEdgeBorders(props)
            let borderColor = colorValue(props["border-color"]) ?? Color.primary
            let borderStyle = RefinelRendererHelpers.resolveBorderStyle(props["border-style"])
            let submitAction = actionValue(props["on-submit"])
            let changeAction = actionValue(props["on-change"])
            let padInsets = RefinelRendererHelpers.resolvedPaddingEdges(props, defaultH: 12, defaultV: 10)
            let marginInsets = RefinelRendererHelpers.resolvedMarginEdges(props)
            let maxLength = RefinelRendererHelpers.resolvedMaxLength(props["max-length"])
            let fill = RefinelRendererHelpers.resolvedAxisFill(
                props: props,
                isRoot: isRoot,
                parentFlexAxis: parentFlexAxis
            )

            RefinelPasswordFieldView(
                stateName: bound?.stateName,
                externalValue: bound?.value ?? "",
                placeholder: placeholder,
                disabled: disabled,
                isItalic: isItalic,
                isTabularNums: isTabularNums,
                submitLabel: submitLabel,
                font: font,
                fgColor: fg,
                bgProp: props["bg"],
                corners: corners,
                borders: borders,
                borderColor: borderColor,
                borderStyle: borderStyle,
                props: props,
                colorScheme: activeColorScheme,
                padInsets: padInsets.edgeInsets,
                marginInsets: marginInsets.edgeInsets,
                maxLength: maxLength,
                widthFill: fill.widthFill,
                heightFill: fill.heightFill,
                onSetState: { name, value in
                    triggerSetState(name: name, value: value)
                    if let action = changeAction {
                        triggerAction(action.name, args: action.args)
                    }
                },
                onSubmit: submitAction.map { action in
                    { triggerAction(action.name, args: action.args) }
                }
            )
            .id(node.id)

        case "spinner":
            let size = numberValue(props["size"]) ?? 24
            let tint = colorValue(props["color"]) ?? .accentColor
            optionalLeafBox(
                ProgressView()
                    .progressViewStyle(.circular)
                    .tint(tint)
                    .frame(width: size, height: size),
                padding: numberValue(props["padding"]),
                margin: numberValue(props["margin"]),
                width: numberValue(props["width"]),
                height: numberValue(props["height"]),
                widthPercent: isRoot ? nil : percentValue(props["width"]),
                heightPercent: isRoot ? nil : percentValue(props["height"]),
                shadow: numberValue(props["shadow"]),
                isRoot: isRoot,
                nodeId: node.id,
                props: props
            )

        case "progress":
            // `progress` intentionally does NOT support `:bg`.
            let progressProps = props.filter { $0.key != "bg" }
            let valNum = numberValue(props["value"]).map(Double.init)
            let maxVal = max(Double(numberValue(props["max"]) ?? 1.0), 0.0001)
            let tint = colorValue(props["color"]) ?? .accentColor
            let barView = Group {
                if let valNum {
                    let clamped = min(max(valNum, 0), maxVal)
                    ProgressView(value: clamped, total: maxVal)
                        .progressViewStyle(.linear)
                        .tint(tint)
                } else {
                    ProgressView()
                        .progressViewStyle(.linear)
                        .tint(tint)
                }
            }
            optionalLeafBox(
                barView,
                padding: numberValue(progressProps["padding"]),
                margin: numberValue(progressProps["margin"]),
                width: numberValue(progressProps["width"]),
                height: numberValue(progressProps["height"]),
                widthPercent: isRoot ? nil : percentValue(progressProps["width"]),
                heightPercent: isRoot ? nil : percentValue(progressProps["height"]),
                shadow: numberValue(progressProps["shadow"]),
                isRoot: isRoot,
                nodeId: node.id,
                props: progressProps
            )

        case "segmented":
            let bound = stateBindValue(props["bind"])
            let currentVal = bound?.value ?? ""
            let options: [String] = {
                if case .stringList(let list) = props["options"] { return list }
                return []
            }()
            let optionNodes = RefinelRendererHelpers.resolveOptionNodes(node)
            let needsHybrid = !optionNodes.isEmpty && RefinelRendererHelpers.segmentedNeedsHybrid(
                optionNodes,
                effectiveProps: { resolvedProps(for: $0) }
            )
            let disabled = boolValue(props["disabled"]) ?? false
            let accent = colorValue(props["accent"]) ?? .accentColor
            let changeAction = actionValue(props["on-change"])
            let baseFg = colorValue(props["color"]) ?? Color.primary
            let baseSize = numberValue(props["size"]) ?? 13
            let disabledValues: Set<String> = Set(optionNodes.compactMap { optNode in
                let oProps = resolvedProps(for: optNode)
                guard boolValue(oProps["disabled"]) == true else { return nil }
                return stringValue(oProps["value"]) ?? ""
            })

            let segmentedView = Group {
                if needsHybrid {
                    let activeBg = RefinelRendererHelpers.adaptiveNeutralSurface(for: activeColorScheme)
                    HStack(spacing: 4) {
                        ForEach(optionNodes) { optNode in
                            let oProps = resolvedProps(for: optNode)
                            let optVal = stringValue(oProps["value"]) ?? ""
                            let optLabel = RefinelRendererHelpers.applyTextTransform(
                                stringValue(oProps["label"]) ?? "",
                                props: oProps,
                                fallbackProps: props
                            )
                            let optIconData = iconDataValue(oProps["icon"])
                            let optDisabled = boolValue(oProps["disabled"]) ?? false
                            let optAccent = colorValue(oProps["accent"]) ?? accent
                            let optFg = colorValue(oProps["color"]) ?? baseFg
                            let optSize = numberValue(oProps["size"]) ?? baseSize
                            let optFont = RefinelTypography.resolveFont(
                                fontProp: oProps["font"] ?? props["font"],
                                size: optSize,
                                weightKeyword: keywordValue(oProps["weight"]) ?? keywordValue(props["weight"]),
                                defaultWeight: "medium"
                            )
                            let optChildren = RefinelRendererHelpers.filterLayoutChildren(optNode.children)
                            let isSelected = optVal == currentVal
                            let isOptDisabled = disabled || optDisabled
                            Button {
                                guard !isOptDisabled else { return }
                                if let name = bound?.stateName {
                                    triggerSetState(name: name, value: .string(optVal))
                                }
                                if let action = changeAction {
                                    triggerAction(action.name, args: action.args)
                                }
                            } label: {
                                Group {
                                    if !optChildren.isEmpty {
                                        renderInlineChildren(optChildren, spacing: 4)
                                    } else {
                                        HStack(spacing: 4) {
                                            if let optIconData {
                                                RefinelVectorIcon(
                                                    icon: optIconData,
                                                    size: optSize,
                                                    color: isSelected ? optAccent : optFg
                                                )
                                            }
                                            if !optLabel.isEmpty {
                                                Text(optLabel)
                                                    .lineLimit(1)
                                            }
                                        }
                                        .font(optFont)
                                    }
                                }
                                .foregroundStyle(isSelected ? optAccent : optFg)
                                .frame(maxWidth: .infinity, minHeight: 28)
                                .padding(.horizontal, 10)
                                .padding(.vertical, 4)
                                .background(
                                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                                        .fill(isSelected ? activeBg : Color.clear)
                                        .shadow(color: isSelected ? Color.black.opacity(0.08) : .clear, radius: 2, x: 0, y: 1)
                                )
                                .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                            .disabled(isOptDisabled)
                            .opacity(optDisabled ? 0.45 : 1.0)
                            .accessibilityAddTraits(isSelected ? [.isButton, .isSelected] : .isButton)
                        }
                    }
                    .padding(3)
                    .background(
                        RoundedRectangle(cornerRadius: 8, style: .continuous)
                            .fill(Color.primary.opacity(0.08))
                    )
                } else {
                    Picker("", selection: Binding(
                        get: { currentVal },
                        set: { next in
                            guard !disabled, !disabledValues.contains(next) else { return }
                            if let name = bound?.stateName {
                                triggerSetState(name: name, value: .string(next))
                            }
                            if let action = changeAction {
                                triggerAction(action.name, args: action.args)
                            }
                        }
                    )) {
                        if !optionNodes.isEmpty {
                            ForEach(optionNodes) { optNode in
                                let oProps = resolvedProps(for: optNode)
                                let optVal = stringValue(oProps["value"]) ?? ""
                                let optLabel = RefinelRendererHelpers.applyTextTransform(
                                    stringValue(oProps["label"]) ?? "",
                                    props: oProps,
                                    fallbackProps: props
                                )
                                let optIconData = iconDataValue(oProps["icon"])
                                let optDisabled = boolValue(oProps["disabled"]) ?? false
                                Group {
                                    if let optIconData, optLabel.isEmpty {
                                        RefinelVectorIcon(icon: optIconData, size: baseSize, color: baseFg)
                                    } else {
                                        Text(optLabel.isEmpty ? optVal : optLabel)
                                    }
                                }
                                .tag(optVal)
                                .disabled(optDisabled)
                            }
                        } else {
                            ForEach(options, id: \.self) { opt in
                                Text(opt).tag(opt)
                            }
                        }
                    }
                    .pickerStyle(.segmented)
                    .labelsHidden()
                    .tint(accent)
                }
            }
            .disabled(disabled)
            .opacity(disabled ? 0.5 : 1.0)

            optionalLeafBox(
                segmentedView,
                padding: numberValue(props["padding"]),
                margin: numberValue(props["margin"]),
                width: numberValue(props["width"]),
                height: numberValue(props["height"]),
                widthPercent: isRoot ? nil : percentValue(props["width"]),
                heightPercent: isRoot ? nil : percentValue(props["height"]),
                shadow: numberValue(props["shadow"]),
                isRoot: isRoot,
                nodeId: node.id,
                props: props
            )

        case "stepper":
            let bound = stateBindValue(props["bind"])
            let label = stringValue(props["label"]) ?? ""
            let minVal = Double(numberValue(props["min"]) ?? 0)
            let maxVal = max(minVal, Double(numberValue(props["max"]) ?? 100))
            let stepVal = max(Double(numberValue(props["step"]) ?? 1), 0.0001)
            let disabled = boolValue(props["disabled"]) ?? false
            let accent = colorValue(props["accent"]) ?? .accentColor
            let fg = colorValue(props["color"]) ?? Color.primary
            let changeAction = actionValue(props["on-change"])
            let isInt = isIntBoundState(bound?.stateName)
            let curVal = min(max(Double(bound?.value ?? "") ?? minVal, minVal), maxVal)
            let formattedVal = RefinelRendererHelpers.formatStepperValue(curVal, isInt: isInt)
            let labelWithVal = label.isEmpty ? formattedVal : "\(label): \(formattedVal)"
            let labelChildren = RefinelRendererHelpers.filterLayoutChildren(node.children)
            optionalLeafBox(
                Stepper(
                    value: Binding<Double>(
                        get: { curVal },
                        set: { next in
                            guard !disabled else { return }
                            let clamped = min(max(next, minVal), maxVal)
                            if let name = bound?.stateName {
                                triggerSetState(
                                    name: name,
                                    value: isInt ? .int(Int64(clamped.rounded())) : .float(clamped)
                                )
                            }
                            if let action = changeAction {
                                triggerAction(action.name, args: action.args)
                            }
                        }
                    ),
                    in: minVal...maxVal,
                    step: stepVal
                ) {
                    if !labelChildren.isEmpty {
                        HStack(spacing: 8) {
                            renderInlineChildren(labelChildren, spacing: 0)
                            Text(formattedVal)
                                .foregroundStyle(fg)
                                .monospacedDigit()
                        }
                    } else {
                        Text(labelWithVal)
                            .foregroundStyle(fg)
                            .monospacedDigit()
                    }
                }
                .tint(accent)
                .disabled(disabled)
                .opacity(disabled ? 0.5 : 1.0),
                padding: numberValue(props["padding"]),
                margin: numberValue(props["margin"]),
                width: numberValue(props["width"]),
                height: numberValue(props["height"]),
                widthPercent: isRoot ? nil : percentValue(props["width"]),
                heightPercent: isRoot ? nil : percentValue(props["height"]),
                shadow: numberValue(props["shadow"]),
                isRoot: isRoot,
                nodeId: node.id,
                props: props
            )

        case "link":
            let urlStr = (stringValue(props["url"]) ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            let labelText = RefinelRendererHelpers.applyTextTransform(stringValue(props["label"]) ?? "", props: props)
            let iconData = iconDataValue(props["icon"])
            let disabled = boolValue(props["disabled"]) ?? false
            let size = numberValue(props["size"]) ?? 16
            let font = RefinelTypography.resolveFont(
                fontProp: props["font"],
                size: size,
                weightKeyword: keywordValue(props["weight"]),
                defaultWeight: "medium"
            )
            let isItalic = boolValue(props["italic"]) ?? false
            let isTabularNums = boolValue(props["tabular-nums"]) ?? false
            let underline = boolValue(props["underline"]) ?? true
            let fg = colorValue(props["color"]) ?? Color.accentColor
            let labelChildren = RefinelRendererHelpers.filterLayoutChildren(node.children)
            let linkLabel = Group {
                if !labelChildren.isEmpty {
                    renderInlineChildren(labelChildren, spacing: 0)
                } else {
                    HStack(spacing: 6) {
                        if let iconData {
                            RefinelVectorIcon(icon: iconData, size: size, color: fg)
                        }
                        if !labelText.isEmpty {
                            Text(labelText)
                                .font(font)
                                .italic(isItalic)
                                .modifier(RefinelTabularNumsModifier(enabled: isTabularNums))
                                .underline(underline)
                        }
                    }
                }
            }
            .foregroundStyle(fg)
            let linkView = Group {
                if !disabled, isAllowedExternalURL(urlStr), let destination = URL(string: urlStr) {
                    Link(destination: destination) {
                        linkLabel
                    }
                } else {
                    linkLabel
                }
            }
            .disabled(disabled)
            .opacity(disabled ? 0.5 : 1.0)
            optionalLeafBox(
                linkView,
                padding: numberValue(props["padding"]),
                margin: numberValue(props["margin"]),
                width: numberValue(props["width"]),
                height: numberValue(props["height"]),
                widthPercent: isRoot ? nil : percentValue(props["width"]),
                heightPercent: isRoot ? nil : percentValue(props["height"]),
                shadow: numberValue(props["shadow"]),
                isRoot: isRoot,
                nodeId: node.id,
                props: props
            )

        case "tabs":
            let bound = stateBindValue(props["bind"])
            let currentVal = bound?.value ?? ""
            let isBottom = keywordValue(props["position"])?.lowercased() == "bottom"
            let changeAction = actionValue(props["on-change"])
            let accent = colorValue(props["accent"]) ?? .accentColor
            let tabNodes = node.children.filter { $0.kind == "tab" }
            let activeIdx = RefinelRendererHelpers.resolveActiveTabIndex(
                tabs: tabNodes,
                boundValue: currentVal,
                effectiveProps: { resolvedProps(for: $0) }
            )
            let safeSelectedVal = RefinelRendererHelpers.resolveSafeTabBindingValue(
                tabs: tabNodes,
                boundValue: currentVal,
                effectiveProps: { resolvedProps(for: $0) }
            )
            let disabledValues: Set<String> = Set(tabNodes.compactMap { tabNode in
                let tProps = resolvedProps(for: tabNode)
                guard boolValue(tProps["disabled"]) == true else { return nil }
                return stringValue(tProps["value"]) ?? ""
            })
            let safeTabBinding = Binding<String>(
                get: { safeSelectedVal },
                set: { next in
                    guard !disabledValues.contains(next) else { return }
                    if let name = bound?.stateName {
                        triggerSetState(name: name, value: .string(next))
                    }
                    if let action = changeAction {
                        triggerAction(action.name, args: action.args)
                    }
                }
            )
            let hasExplicitHeight = props["height"] != nil
            let needsMinHeight = !isRoot && !hasExplicitHeight

            let nativeTabView = TabView(selection: safeTabBinding) {
                ForEach(tabNodes) { tabNode in
                    let tProps = resolvedProps(for: tabNode)
                    let tabValue = stringValue(tProps["value"]) ?? ""
                    let tabLabel = RefinelRendererHelpers.applyTextTransform(
                        stringValue(tProps["label"]) ?? "",
                        props: tProps
                    )
                    let tabIconData = iconDataValue(tProps["icon"])
                    let tabChildren = RefinelRendererHelpers.filterLayoutChildren(tabNode.children)
                    let tabIfEntries = collectIfTransitionEntries(tabChildren)
                    Group {
                        if tabChildren.count == 1, let single = tabChildren.first {
                            renderStackItem(
                                single,
                                childScrollV: ancestorScrollV,
                                childScrollH: ancestorScrollH,
                                parentFlexAxis: nil
                            )
                        } else {
                            VStack(alignment: .leading, spacing: 0) {
                                ForEach(tabChildren) { child in
                                    renderStackItem(
                                        child,
                                        childScrollV: ancestorScrollV,
                                        childScrollH: ancestorScrollH,
                                        parentFlexAxis: nil
                                    )
                                }
                            }
                        }
                    }
                    .modifier(RefinelIfTransitionAnimationsModifier(entries: tabIfEntries))
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                    .tabItem {
                        if let tabIconData {
                            if !tabIconData.shapes.isEmpty {
                                Label {
                                    Text(tabLabel)
                                } icon: {
                                    RefinelVectorIcon(icon: tabIconData, size: 16, color: accent)
                                }
                            } else {
                                Label(tabLabel, systemImage: RefinelIcons.sfSymbolName(for: tabIconData.name))
                            }
                        } else {
                            Text(tabLabel)
                        }
                    }
                    .tag(tabValue)
                }
            }
            .tint(accent)
            .frame(minHeight: needsMinHeight ? 160 : nil)

            let activeTabChildren: [RenderNode] = {
                guard !tabNodes.isEmpty else { return [] }
                let clamped = min(max(activeIdx, 0), tabNodes.count - 1)
                return RefinelRendererHelpers.filterLayoutChildren(tabNodes[clamped].children)
            }()
            let activeIfEntries = collectIfTransitionEntries(activeTabChildren)
            let activeBody = Group {
                if activeTabChildren.count == 1, let single = activeTabChildren.first {
                    renderStackItem(
                        single,
                        childScrollV: ancestorScrollV,
                        childScrollH: ancestorScrollH,
                        parentFlexAxis: nil
                    )
                } else {
                    VStack(alignment: .leading, spacing: 0) {
                        ForEach(activeTabChildren) { child in
                            renderStackItem(
                                child,
                                childScrollV: ancestorScrollV,
                                childScrollH: ancestorScrollH,
                                parentFlexAxis: nil
                            )
                        }
                    }
                }
            }
            .modifier(RefinelIfTransitionAnimationsModifier(entries: activeIfEntries))

            let segmentedTabPicker = Picker("", selection: safeTabBinding) {
                ForEach(tabNodes) { tabNode in
                    let tProps = resolvedProps(for: tabNode)
                    let tabValue = stringValue(tProps["value"]) ?? ""
                    let tabLabel = RefinelRendererHelpers.applyTextTransform(
                        stringValue(tProps["label"]) ?? "",
                        props: tProps
                    )
                    let tabIconData = iconDataValue(tProps["icon"])
                    let tabDisabled = boolValue(tProps["disabled"]) ?? false
                    Group {
                        if let tabIconData, tabLabel.isEmpty {
                            RefinelVectorIcon(icon: tabIconData, size: 16, color: accent)
                        } else {
                            Text(tabLabel.isEmpty ? tabValue : tabLabel)
                        }
                    }
                    .tag(tabValue)
                    .disabled(tabDisabled)
                }
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .tint(accent)

            let customTabHeader = HStack(spacing: 0) {
                ForEach(Array(tabNodes.enumerated()), id: \.element.id) { _, tabNode in
                    let tProps = resolvedProps(for: tabNode)
                    let tabValue = stringValue(tProps["value"]) ?? ""
                    let rawTabLabel = stringValue(tProps["label"]) ?? ""
                    let tabLabel = RefinelRendererHelpers.applyTextTransform(
                        rawTabLabel.isEmpty ? tabValue : rawTabLabel,
                        props: tProps,
                        fallbackProps: props
                    )
                    let tabIconData = iconDataValue(tProps["icon"])
                    let tabDisabled = boolValue(tProps["disabled"]) ?? false
                    let isSelected = tabValue == safeSelectedVal
                    let tabAccent = colorValue(tProps["accent"]) ?? accent
                    let baseFg = colorValue(tProps["color"])
                        ?? colorValue(props["color"])
                        ?? Color.primary
                    let labelFg = isSelected ? tabAccent : baseFg
                    let tabSize = numberValue(tProps["size"]) ?? numberValue(props["size"]) ?? 14
                    let tabWeight = keywordValue(tProps["weight"]) ?? keywordValue(props["weight"])
                    let tabFont = RefinelTypography.resolveFont(
                        fontProp: tProps["font"] ?? props["font"],
                        size: tabSize,
                        weightKeyword: tabWeight,
                        defaultWeight: "semibold"
                    )
                    Button {
                        guard !tabDisabled else { return }
                        safeTabBinding.wrappedValue = tabValue
                    } label: {
                        HStack(spacing: 6) {
                            if let tabIconData {
                                RefinelVectorIcon(icon: tabIconData, size: 16, color: labelFg)
                            }
                            Text(tabLabel)
                                .font(tabFont)
                                .foregroundStyle(labelFg)
                        }
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, 12)
                        .background(isSelected ? tabAccent.opacity(0.14) : Color.clear)
                        .overlay(alignment: .bottom) {
                            Rectangle()
                                .fill(isSelected ? tabAccent : Color.clear)
                                .frame(height: 2)
                        }
                    }
                    .buttonStyle(.plain)
                    .disabled(tabDisabled)
                    .id(tabNode.id)
                }
            }

            let tabsContent = Group {
                #if os(macOS)
                if isBottom {
                    VStack(alignment: .leading, spacing: 0) {
                        activeBody
                            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                        Divider()
                        customTabHeader
                    }
                } else {
                    VStack(alignment: .leading, spacing: 0) {
                        customTabHeader
                        activeBody
                            .frame(maxWidth: .infinity, alignment: .topLeading)
                    }
                }
                #else
                if isBottom {
                    nativeTabView
                } else {
                    VStack(alignment: .leading, spacing: 0) {
                        segmentedTabPicker
                            .padding(.bottom, 8)
                        activeBody
                            .frame(maxWidth: .infinity, alignment: .topLeading)
                    }
                }
                #endif
            }

            containerStyled(
                tabsContent,
                props: props,
                alignment: .topLeading,
                defaultFillWidth: true
            )

        case "radio-group":
            let bound = stateBindValue(props["bind"])
            let currentVal = bound?.value ?? ""
            let options: [String] = {
                if case .stringList(let list) = props["options"] { return list }
                return []
            }()
            let optionNodes = RefinelRendererHelpers.resolveOptionNodes(node)
            let hasRich = !optionNodes.isEmpty && RefinelRendererHelpers.hasRichOptions(
                optionNodes,
                effectiveProps: { resolvedProps(for: $0) }
            )
            let isHorizontal = keywordValue(props["direction"])?.lowercased() == "horizontal"
            let gap = numberValue(props["gap"]) ?? 8
            let disabled = boolValue(props["disabled"]) ?? false
            let accent = colorValue(props["accent"]) ?? .accentColor
            let fg = colorValue(props["color"]) ?? Color.primary
            let size = numberValue(props["size"]) ?? 16
            let font = RefinelTypography.resolveFont(
                fontProp: props["font"],
                size: size,
                weightKeyword: keywordValue(props["weight"]),
                defaultWeight: "regular"
            )
            let changeAction = actionValue(props["on-change"])
            let disabledValues: Set<String> = Set(optionNodes.compactMap { optNode in
                let oProps = resolvedProps(for: optNode)
                guard boolValue(oProps["disabled"]) == true else { return nil }
                return stringValue(oProps["value"]) ?? ""
            })

            let radioRowItems = Group {
                if !optionNodes.isEmpty {
                    ForEach(optionNodes) { optNode in
                        let oProps = resolvedProps(for: optNode)
                        let optVal = stringValue(oProps["value"]) ?? ""
                        let optLabel = RefinelRendererHelpers.applyTextTransform(
                            stringValue(oProps["label"]) ?? "",
                            props: oProps,
                            fallbackProps: props
                        )
                        let optIconData = iconDataValue(oProps["icon"])
                        let optDisabled = boolValue(oProps["disabled"]) ?? false
                        let optAccent = colorValue(oProps["accent"]) ?? accent
                        let optFg = colorValue(oProps["color"]) ?? fg
                        let optSize = numberValue(oProps["size"]) ?? size
                        let optFont = RefinelTypography.resolveFont(
                            fontProp: oProps["font"] ?? props["font"],
                            size: optSize,
                            weightKeyword: keywordValue(oProps["weight"]) ?? keywordValue(props["weight"]),
                            defaultWeight: "regular"
                        )
                        let optChildren = RefinelRendererHelpers.filterLayoutChildren(optNode.children)
                        let isSelected = optVal == currentVal
                        let isOptDisabled = disabled || optDisabled
                        Button {
                            guard !isOptDisabled else { return }
                            if let name = bound?.stateName {
                                triggerSetState(name: name, value: .string(optVal))
                            }
                            if let action = changeAction {
                                triggerAction(action.name, args: action.args)
                            }
                        } label: {
                            HStack(spacing: 8) {
                                ZStack {
                                    Circle()
                                        .strokeBorder(
                                            isSelected ? optAccent : optFg.opacity(0.45),
                                            lineWidth: 2
                                        )
                                        .frame(width: 20, height: 20)
                                    if isSelected {
                                        Circle()
                                            .fill(optAccent)
                                            .frame(width: 10, height: 10)
                                    }
                                }
                                if !optChildren.isEmpty {
                                    renderInlineChildren(optChildren, spacing: 4)
                                } else if let optIconData {
                                    if optLabel.isEmpty {
                                        RefinelVectorIcon(icon: optIconData, size: optSize, color: optFg)
                                    } else {
                                        Label {
                                            Text(optLabel)
                                        } icon: {
                                            RefinelVectorIcon(icon: optIconData, size: optSize, color: optFg)
                                        }
                                        .font(optFont)
                                        .foregroundStyle(optFg)
                                    }
                                } else {
                                    Text(optLabel.isEmpty ? optVal : optLabel)
                                        .font(optFont)
                                        .foregroundStyle(optFg)
                                }
                            }
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .disabled(isOptDisabled)
                        .opacity(optDisabled ? 0.45 : 1.0)
                        .accessibilityAddTraits(isSelected ? [.isButton, .isSelected] : .isButton)
                    }
                } else {
                    ForEach(Array(options.enumerated()), id: \.offset) { _, option in
                        let isSelected = option == currentVal
                        Button {
                            guard !disabled else { return }
                            if let name = bound?.stateName {
                                triggerSetState(name: name, value: .string(option))
                            }
                            if let action = changeAction {
                                triggerAction(action.name, args: action.args)
                            }
                        } label: {
                            HStack(spacing: 8) {
                                ZStack {
                                    Circle()
                                        .strokeBorder(
                                            isSelected ? accent : fg.opacity(0.45),
                                            lineWidth: 2
                                        )
                                        .frame(width: 20, height: 20)
                                    if isSelected {
                                        Circle()
                                            .fill(accent)
                                            .frame(width: 10, height: 10)
                                    }
                                }
                                Text(option)
                                    .font(font)
                                    .foregroundStyle(fg)
                            }
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .disabled(disabled)
                        .accessibilityAddTraits(isSelected ? [.isButton, .isSelected] : .isButton)
                    }
                }
            }

            let rowGroupView = Group {
                if isHorizontal {
                    HStack(alignment: .center, spacing: gap) {
                        radioRowItems
                    }
                } else {
                    VStack(alignment: .leading, spacing: gap) {
                        radioRowItems
                    }
                }
            }
            .opacity(disabled ? 0.5 : 1.0)

            #if os(macOS)
            let groupView = Group {
                if !hasRich {
                    let picker = Picker("", selection: Binding(
                        get: { currentVal },
                        set: { next in
                            guard !disabled, !disabledValues.contains(next) else { return }
                            if let name = bound?.stateName {
                                triggerSetState(name: name, value: .string(next))
                            }
                            if let action = changeAction {
                                triggerAction(action.name, args: action.args)
                            }
                        }
                    )) {
                        if !optionNodes.isEmpty {
                            ForEach(optionNodes) { optNode in
                                let oProps = resolvedProps(for: optNode)
                                let optVal = stringValue(oProps["value"]) ?? ""
                                let optLabel = RefinelRendererHelpers.applyTextTransform(
                                    stringValue(oProps["label"]) ?? "",
                                    props: oProps,
                                    fallbackProps: props
                                )
                                let optIconData = iconDataValue(oProps["icon"])
                                let optDisabled = boolValue(oProps["disabled"]) ?? false
                                let optFg = colorValue(oProps["color"]) ?? fg
                                let optSize = numberValue(oProps["size"]) ?? size
                                let optFont = RefinelTypography.resolveFont(
                                    fontProp: oProps["font"] ?? props["font"],
                                    size: optSize,
                                    weightKeyword: keywordValue(oProps["weight"]) ?? keywordValue(props["weight"]),
                                    defaultWeight: "regular"
                                )
                                let display = optLabel.isEmpty ? optVal : optLabel
                                Group {
                                    if let optIconData {
                                        if !optIconData.shapes.isEmpty {
                                            Label {
                                                Text(display)
                                            } icon: {
                                                RefinelVectorIcon(icon: optIconData, size: optSize, color: optFg)
                                            }
                                        } else {
                                            Label(display, systemImage: RefinelIcons.sfSymbolName(for: optIconData.name))
                                        }
                                    } else {
                                        Text(display)
                                    }
                                }
                                .font(optFont)
                                .foregroundStyle(optFg)
                                .tag(optVal)
                                .disabled(optDisabled)
                            }
                        } else {
                            ForEach(options, id: \.self) { opt in
                                Text(opt)
                                    .font(font)
                                    .foregroundStyle(fg)
                                    .tag(opt)
                            }
                        }
                    }
                    .labelsHidden()
                    .pickerStyle(.radioGroup)
                    .tint(accent)
                    .disabled(disabled)
                    .opacity(disabled ? 0.5 : 1.0)
                    if isHorizontal {
                        picker.horizontalRadioGroupLayout()
                    } else {
                        picker
                    }
                } else {
                    rowGroupView
                }
            }
            #else
            let groupView = rowGroupView
            #endif

            optionalLeafBox(
                groupView,
                padding: numberValue(props["padding"]),
                margin: numberValue(props["margin"]),
                width: numberValue(props["width"]),
                height: numberValue(props["height"]),
                widthPercent: isRoot ? nil : percentValue(props["width"]),
                heightPercent: isRoot ? nil : percentValue(props["height"]),
                shadow: numberValue(props["shadow"]),
                isRoot: isRoot,
                nodeId: node.id,
                props: props
            )

        case "disclosure":
            let bound = stateBindValue(props["bind"])
            let isExpanded = bound?.value == "true"
            let label = RefinelRendererHelpers.applyTextTransform(stringValue(props["label"]) ?? "", props: props)
            let iconData = iconDataValue(props["icon"])
            let disabled = boolValue(props["disabled"]) ?? false
            let gap = numberValue(props["gap"]) ?? 8
            let accent = colorValue(props["accent"])
            let fg = colorValue(props["color"]) ?? Color.primary
            let size = numberValue(props["size"]) ?? 16
            let font = RefinelTypography.resolveFont(
                fontProp: props["font"],
                size: size,
                weightKeyword: keywordValue(props["weight"]),
                defaultWeight: "medium"
            )
            let changeAction = actionValue(props["on-change"])
            let split = RefinelRendererHelpers.splitDisclosureChildren(node.children)
            let headerNode = split.header
            let bodyChildren = split.body
            let ifEntries = collectIfTransitionEntries(bodyChildren)

            let disclosureBinding = Binding<Bool>(
                get: { isExpanded },
                set: { next in
                    guard !disabled else { return }
                    if let name = bound?.stateName {
                        triggerSetState(name: name, value: .bool(next))
                    }
                    if let action = changeAction {
                        triggerAction(action.name, args: action.args)
                    }
                }
            )

            let disclosureContent = DisclosureGroup(isExpanded: disclosureBinding) {
                VStack(alignment: .leading, spacing: gap) {
                    ForEach(bodyChildren) { child in
                        renderStackItem(
                            child,
                            childScrollV: ancestorScrollV,
                            childScrollH: ancestorScrollH,
                            parentFlexAxis: nil
                        )
                    }
                }
                .modifier(RefinelIfTransitionAnimationsModifier(entries: ifEntries))
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.top, gap)
            } label: {
                if let headerNode {
                    let hProps = resolvedProps(for: headerNode)
                    let hGap = numberValue(hProps["gap"]) ?? 8
                    let hAlign = verticalAlignment(from: keywordValue(hProps["align"]))
                    let hPad = RefinelRendererHelpers.resolvedPaddingEdges(hProps)
                    let hCorners = resolvedCornerRadii(hProps, defaultRadius: 0)
                    let hDir = RefinelRendererHelpers.resolveLayoutDirection(hProps["layout-direction"])
                    let hFg = colorValue(hProps["color"]) ?? fg
                    let hFont = RefinelTypography.resolveFont(
                        fontProp: hProps["font"] ?? props["font"],
                        size: numberValue(hProps["size"]) ?? size,
                        weightKeyword: keywordValue(hProps["weight"]) ?? keywordValue(props["weight"]),
                        defaultWeight: "medium"
                    )
                    let hChildren = RefinelRendererHelpers.filterLayoutChildren(headerNode.children)
                    let hRow = HStack(alignment: hAlign, spacing: hGap) {
                        ForEach(hChildren) { child in
                            renderStackItem(
                                child,
                                childScrollV: ancestorScrollV,
                                childScrollH: ancestorScrollH,
                                parentFlexAxis: nil
                            )
                        }
                    }
                    .font(hFont)
                    .foregroundStyle(hFg)
                    .padding(hPad.edgeInsets)
                    .background {
                        RefinelBackgroundView(
                            value: hProps["bg"],
                            defaultColor: .clear,
                            colorScheme: activeColorScheme
                        )
                    }
                    .modifier(RefinelLayoutDirectionModifier(direction: hDir))
                    if hCorners.anyPositive {
                        hRow.clipShape(hCorners.shape)
                    } else {
                        hRow
                    }
                } else {
                    HStack(spacing: 8) {
                        if let iconData {
                            RefinelVectorIcon(icon: iconData, size: 16, color: accent ?? fg)
                        }
                        Text(label)
                            .font(font)
                            .foregroundStyle(fg)
                    }
                }
            }
            .tint(accent ?? .accentColor)
            .disabled(disabled)
            .opacity(disabled ? 0.5 : 1.0)

            containerStyled(
                disclosureContent,
                props: props,
                alignment: .topLeading,
                defaultFillWidth: true
            )

        case "divider":
            let vertical = keywordValue(props["orientation"]) == "vertical"
            let thickness = numberValue(props["thickness"]) ?? 1
            let color = colorValue(props["color"]) ?? Color.secondary.opacity(0.25)
            optionalLeafBox(
                Rectangle()
                    .fill(color)
                    .frame(
                        width: vertical ? thickness : nil,
                        height: vertical ? nil : thickness
                    ),
                padding: numberValue(props["padding"]),
                margin: numberValue(props["margin"]),
                width: numberValue(props["width"]),
                height: numberValue(props["height"]),
                widthPercent: isRoot ? nil : percentValue(props["width"]),
                heightPercent: isRoot ? nil : percentValue(props["height"]),
                shadow: numberValue(props["shadow"]),
                isRoot: isRoot,
                nodeId: node.id,
                props: props
            )

        default:
            Text(node.kind)
                .font(.caption.monospaced())
                .foregroundStyle(.secondary)
                .id(node.id)
        }
    }

    private func renderInlineChildren(_ children: [RenderNode], spacing: CGFloat) -> some View {
        HStack(spacing: spacing) {
            ForEach(children) { child in
                renderStackItem(
                    child,
                    childScrollV: ancestorScrollV,
                    childScrollH: ancestorScrollH,
                    parentFlexAxis: nil
                )
            }
        }
    }

    private func resolvedProps(for target: RenderNode) -> [String: ResolvedPropValue] {
        if applyPreviewOverrides {
            return client.effectiveProps(for: target)
        }
        return Dictionary(uniqueKeysWithValues: target.props.map { ($0.name, $0.value) })
    }

    private func childRenderer(
        for child: RenderNode,
        isRoot: Bool,
        ancestorScrollV: Bool = false,
        ancestorScrollH: Bool = false,
        parentFlexAxis: Axis? = nil
    ) -> AnyView {
        AnyView(
            RefinelNodeRenderer(
                node: child,
                client: client,
                isRoot: isRoot,
                applyPreviewOverrides: applyPreviewOverrides,
                onInvokeAction: onInvokeAction,
                onSetState: onSetState,
                ancestorScrollV: ancestorScrollV,
                ancestorScrollH: ancestorScrollH,
                parentFlexAxis: parentFlexAxis
            )
        )
    }

    private func stackHasFlexChildren(_ children: [RenderNode]) -> Bool {
        for child in children {
            if RefinelRendererHelpers.isOverlayKind(child.kind) { continue }
            if child.kind == "if" || child.kind == "for" {
                if stackHasFlexChildren(child.children) { return true }
                continue
            }
            let cProps = resolvedProps(for: child)
            if let flex = numberValue(cProps["flex"]), flex.isFinite, flex > 0 {
                return true
            }
        }
        return false
    }

    private func resolvedFlexLayoutValue(props: [String: ResolvedPropValue]) -> CGFloat {
        guard let axis = parentFlexAxis else { return 0 }
        if let flex = numberValue(props["flex"]), flex.isFinite, flex > 0 {
            return max(0.001, flex)
        }
        if node.kind == "spacer" {
            let mainProp = axis == .horizontal ? props["width"] : props["height"]
            if mainProp == nil {
                return 1
            }
        }
        return 0
    }

    private func collectIfTransitionEntries(_ children: [RenderNode]) -> [RefinelIfTransitionEntry] {
        RefinelRendererHelpers.collectIfTransitionEntries(
            children: children,
            effectiveProps: { resolvedProps(for: $0) }
        )
    }

    @ViewBuilder
    private func renderStackItem(
        _ child: RenderNode,
        childScrollV: Bool,
        childScrollH: Bool,
        parentFlexAxis: Axis?
    ) -> some View {
        if child.kind == "if" {
            let ifProps = resolvedProps(for: child)
            let transition = RefinelRendererHelpers.resolveIfTransition(ifProps["transition"])
            if let active = child.children.first {
                if let transition {
                    childRenderer(
                        for: active,
                        isRoot: false,
                        ancestorScrollV: childScrollV,
                        ancestorScrollH: childScrollH,
                        parentFlexAxis: parentFlexAxis
                    )
                    .id("\(child.id):\(child.activeBranch ?? true):\(active.id)")
                    .zIndex(resolvedZIndex(for: active))
                    .transition(transition)
                } else {
                    childRenderer(
                        for: active,
                        isRoot: false,
                        ancestorScrollV: childScrollV,
                        ancestorScrollH: childScrollH,
                        parentFlexAxis: parentFlexAxis
                    )
                    .zIndex(resolvedZIndex(for: active))
                }
            }
        } else {
            childRenderer(
                for: child,
                isRoot: false,
                ancestorScrollV: childScrollV,
                ancestorScrollH: childScrollH,
                parentFlexAxis: parentFlexAxis
            )
            .zIndex(resolvedZIndex(for: child))
        }
    }

    private func isIntBoundState(_ stateName: String?) -> Bool {
        guard let stateName, let snap = client.snapshot else { return false }
        let val = snap.state[stateName] ?? snap.sharedState[stateName]
        if case .int = val { return true }
        return false
    }

    private func triggerAction(_ action: String, args: [RuntimeValue]) {
        if let onInvokeAction {
            onInvokeAction(action, args)
        } else {
            client.invokeAction(action, args: args)
        }
    }

    private func triggerAnimationEvent(event: String, sourceId: String) {
        client.invokeEvent(event, sourceId: sourceId)
    }

    private func triggerSetState(name: String, value: RuntimeValue) {
        if let onSetState {
            onSetState(name, value)
        } else {
            client.setState(name: name, value: value)
        }
    }

    @ViewBuilder
    private func provideParentSizeIfNeeded<Content: View>(
        _ content: Content,
        alignment: Alignment
    ) -> some View {
        if node.children.contains(where: subtreeHasPercentSize) {
            content.refinelProvideParentSize(alignment: alignment)
        } else {
            content
        }
    }

    private func resolvedZIndex(for child: RenderNode) -> Double {
        if child.kind == "if", let active = child.children.first {
            return resolvedZIndex(for: active)
        }
        let childProps: [String: ResolvedPropValue]
        if applyPreviewOverrides {
            childProps = client.effectiveProps(for: child)
        } else {
            childProps = Dictionary(uniqueKeysWithValues: child.props.map { ($0.name, $0.value) })
        }
        return RefinelRendererHelpers.resolvedZIndex(childProps)
    }

    @ViewBuilder
    private func stackChildren(
        children: [RenderNode],
        justify: String?,
        childScrollV: Bool,
        childScrollH: Bool,
        parentFlexAxis: Axis?
    ) -> some View {
        let normalized = justify?.lowercased()
        let freeAxis = parentFlexAxis == nil
        let outerBefore = freeAxis && (normalized == "center" || normalized == "end" || normalized == "space-around" || normalized == "around" || normalized == "space-evenly" || normalized == "evenly")
        let outerAfter = freeAxis && (normalized == "center" || normalized == "space-around" || normalized == "around" || normalized == "space-evenly" || normalized == "evenly")
        let innerSpacers = !freeAxis ? 0 : (
            normalized == "space-around" || normalized == "around" ? 2 :
            (normalized == "space-between" || normalized == "between" || normalized == "space-evenly" || normalized == "evenly" ? 1 : 0)
        )
        if outerBefore {
            Spacer(minLength: 0)
        }
        ForEach(Array(children.enumerated()), id: \.element.id) { index, child in
            if innerSpacers > 0 && index > 0 {
                ForEach(0..<innerSpacers, id: \.self) { _ in
                    Spacer(minLength: 0)
                }
            }
            renderStackItem(
                child,
                childScrollV: childScrollV,
                childScrollH: childScrollH,
                parentFlexAxis: parentFlexAxis
            )
        }
        if outerAfter {
            Spacer(minLength: 0)
        }
    }

    private func scrollAxes(from value: ResolvedPropValue?) -> Axis.Set? {
        if case .bool(let enabled) = value {
            return enabled ? .vertical : nil
        }
        switch keywordValue(value)?.lowercased() {
        case "vertical", "y": return .vertical
        case "horizontal", "x": return .horizontal
        case "both", "xy": return [.horizontal, .vertical]
        default: return nil
        }
    }

    private func containerWrapEnabled(_ value: ResolvedPropValue?) -> Bool {
        if case .bool(let enabled) = value {
            return enabled
        }
        return keywordValue(value)?.lowercased() == "wrap"
    }

    @ViewBuilder
    private func wrapInScrollViewIfNeeded<Content: View>(
        _ content: Content,
        axes: Axis.Set?,
        onRefresh: (name: String, args: [RuntimeValue])? = nil
    ) -> some View {
        if let axes {
            if let onRefresh {
                ScrollView(axes) {
                    content
                }
                .refreshable {
                    triggerAction(onRefresh.name, args: onRefresh.args)
                }
            } else {
                ScrollView(axes) {
                    content
                }
            }
        } else {
            content
        }
    }

    private func flattenedGridChildren(_ children: [RenderNode]) -> [RenderNode] {
        var result: [RenderNode] = []
        for child in children {
            if RefinelRendererHelpers.isOverlayKind(child.kind) { continue }
            if child.kind == "if" || child.kind == "for" {
                result.append(contentsOf: flattenedGridChildren(child.children))
            } else {
                result.append(child)
            }
        }
        return result
    }

    private func applyHostGestures<Content: View>(
        _ content: Content,
        props: [String: ResolvedPropValue],
        sourceID: String
    ) -> AnyView {
        let tapAction = actionValue(props["on-tap"])
        let doubleTapAction = actionValue(props["on-double-tap"])
        let longPressAction = actionValue(props["on-long-press"])
        let hasTapTrigger = client.hasAnimationTrigger(event: "tap", sourceId: sourceID)
        let hasAny = tapAction != nil || doubleTapAction != nil || longPressAction != nil || hasTapTrigger

        var view: AnyView = hasAny ? AnyView(content.contentShape(Rectangle())) : AnyView(content)
        if let doubleTapAction {
            view = AnyView(view.onTapGesture(count: 2) {
                triggerAction(doubleTapAction.name, args: doubleTapAction.args)
            })
        }
        if tapAction != nil || hasTapTrigger {
            view = AnyView(view.onTapGesture {
                if let tapAction {
                    triggerAction(tapAction.name, args: tapAction.args)
                }
                if hasTapTrigger {
                    triggerAnimationEvent(event: "tap", sourceId: sourceID)
                }
            })
        }
        if let longPressAction {
            view = AnyView(view.onLongPressGesture {
                triggerAction(longPressAction.name, args: longPressAction.args)
            })
        }
        return view
    }

    private func containerStyled<Content: View>(
        _ content: Content,
        props: [String: ResolvedPropValue],
        alignment: Alignment,
        defaultFillWidth: Bool = false
    ) -> AnyView {
        let padInsets = RefinelRendererHelpers.resolvedPaddingEdges(props)
        let marginInsets = RefinelRendererHelpers.resolvedMarginEdges(props)
        let fill = RefinelRendererHelpers.resolvedAxisFill(
            props: props,
            isRoot: isRoot,
            parentFlexAxis: parentFlexAxis,
            defaultFillWidth: defaultFillWidth
        )
        let widthVal = fill.flexFillW ? nil : numberValue(props["width"])
        let heightVal = fill.flexFillH ? nil : numberValue(props["height"])
        let widthPercentVal = (isRoot || fill.flexFillW) ? nil : percentValue(props["width"])
        let heightPercentVal = (isRoot || fill.flexFillH) ? nil : percentValue(props["height"])
        let widthFill = fill.widthFill
        let heightFill = fill.heightFill
        let backdropBlur = numberValue(props["backdrop-blur"]) ?? 0
        let cornerRadii = resolvedCornerRadii(props, defaultRadius: 0)
        let hasCorners = cornerRadii.anyPositive
        let edgeBorders = resolvedEdgeBorders(props)
        let borderColor = colorValue(props["border-color"]) ?? Color.primary
        let borderStyle = RefinelRendererHelpers.resolveBorderStyle(props["border-style"])
        let layoutDir = RefinelRendererHelpers.resolveLayoutDirection(props["layout-direction"])
        let sourceID = node.sourceId ?? node.id

        let padded = provideParentSizeIfNeeded(content, alignment: alignment)
            .padding(padInsets.edgeInsets)
        let aspectApplied = Group {
            if !isRoot, let ratio = positiveNumberValue(props["aspect-ratio"]) {
                padded
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: alignment)
                    .aspectRatio(ratio, contentMode: .fit)
            } else {
                padded
            }
        }
        let framed = applyContainerFrame(
            aspectApplied,
            width: widthVal,
            height: heightVal,
            alignment: alignment,
            isRoot: isRoot
        )
        let percentFramed = framed
            .refinelPercentSize(
                widthPercent: widthPercentVal,
                heightPercent: heightPercentVal,
                alignment: alignment
            )
            .refinelSizeConstraints(
                minWidth: isRoot ? nil : numberValue(props["min-width"]),
                maxWidth: isRoot ? nil : numberValue(props["max-width"]),
                minHeight: isRoot ? nil : numberValue(props["min-height"]),
                maxHeight: isRoot ? nil : numberValue(props["max-height"]),
                minWidthPercent: isRoot ? nil : percentValue(props["min-width"]),
                maxWidthPercent: isRoot ? nil : percentValue(props["max-width"]),
                minHeightPercent: isRoot ? nil : percentValue(props["min-height"]),
                maxHeightPercent: isRoot ? nil : percentValue(props["max-height"]),
                widthFill: widthFill,
                heightFill: heightFill,
                aspectRatio: nil,
                alignment: alignment
            )
        let frosted = percentFramed.modifier(
            RefinelBackdropBlurModifier(radius: backdropBlur, corners: hasCorners ? cornerRadii : nil)
        )
        let backgrounded = frosted.background {
            RefinelBackgroundView(
                value: props["bg"],
                defaultColor: .clear,
                colorScheme: activeColorScheme
            )
            .modifier(RefinelOptionalClipModifier(corners: hasCorners ? cornerRadii : nil))
        }
        let decorated = Group {
            if RefinelRendererHelpers.isClipEnabled(props) {
                backgrounded.clipShape(cornerRadii.shape)
            } else {
                backgrounded
            }
        }
        let shadowed = decorated.modifier(
            RefinelShadowModifier(props: props, colorScheme: activeColorScheme, corners: cornerRadii)
        )
        let bordered = shadowed.modifier(
            RefinelEdgeBorderModifier(
                borders: edgeBorders,
                color: borderColor,
                style: borderStyle,
                corners: cornerRadii
            )
        )
        let tappable = applyHostGestures(bordered, props: props, sourceID: sourceID)
        let identified = tappable
            .modifier(RefinelLayoutDirectionModifier(direction: layoutDir))
            .id(node.id)

        return AnyView(identified.padding(marginInsets.edgeInsets))
    }

    @ViewBuilder
    private func applyContainerFrame<Content: View>(
        _ content: Content,
        width: CGFloat?,
        height: CGFloat?,
        alignment: Alignment,
        isRoot: Bool
    ) -> some View {
        if isRoot {
            content.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: alignment)
        } else if width != nil || height != nil {
            content.frame(width: width, height: height, alignment: alignment)
        } else {
            content
        }
    }

    private func optionalLeafBox<Content: View>(
        _ content: Content,
        padding: CGFloat?,
        margin: CGFloat?,
        width: CGFloat?,
        height: CGFloat?,
        widthPercent: Double?,
        heightPercent: Double?,
        shadow: CGFloat?,
        isRoot: Bool,
        nodeId: String,
        props: [String: ResolvedPropValue] = [:]
    ) -> AnyView {
        let backdropBlur = numberValue(props["backdrop-blur"]) ?? 0
        let corners = resolvedCornerRadii(props, defaultRadius: 0)
        let borders = resolvedEdgeBorders(props)
        let borderColor = colorValue(props["border-color"]) ?? Color.primary
        let borderStyle = RefinelRendererHelpers.resolveBorderStyle(props["border-style"])

        let padInsets = RefinelRendererHelpers.resolvedPaddingEdges(props)
        let marginInsets = RefinelRendererHelpers.resolvedMarginEdges(props)

        let step1 = Group {
            if padInsets.anyPositive {
                content.padding(padInsets.edgeInsets)
            } else if let padding {
                content.padding(padding)
            } else {
                content
            }
        }
        let fill = RefinelRendererHelpers.resolvedAxisFill(
            props: props,
            isRoot: isRoot,
            parentFlexAxis: parentFlexAxis
        )
        let effectiveWidth = fill.flexFillW ? nil : width
        let effectiveHeight = fill.flexFillH ? nil : height
        let effectiveWidthPercent = fill.flexFillW ? nil : widthPercent
        let effectiveHeightPercent = fill.flexFillH ? nil : heightPercent

        let step2Fixed = Group {
            if isRoot {
                step1.frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if effectiveWidth != nil || effectiveHeight != nil {
                step1.frame(width: effectiveWidth, height: effectiveHeight)
            } else {
                step1
            }
        }
        let step2 = step2Fixed
            .refinelPercentSize(
                widthPercent: effectiveWidthPercent,
                heightPercent: effectiveHeightPercent
            )
            .refinelSizeConstraints(
                minWidth: isRoot ? nil : numberValue(props["min-width"]),
                maxWidth: isRoot ? nil : numberValue(props["max-width"]),
                minHeight: isRoot ? nil : numberValue(props["min-height"]),
                maxHeight: isRoot ? nil : numberValue(props["max-height"]),
                minWidthPercent: isRoot ? nil : percentValue(props["min-width"]),
                maxWidthPercent: isRoot ? nil : percentValue(props["max-width"]),
                minHeightPercent: isRoot ? nil : percentValue(props["min-height"]),
                maxHeightPercent: isRoot ? nil : percentValue(props["max-height"]),
                widthFill: fill.widthFill,
                heightFill: fill.heightFill,
                aspectRatio: isRoot ? nil : positiveNumberValue(props["aspect-ratio"])
            )
        let step3 = step2
            .modifier(RefinelBackdropBlurModifier(radius: backdropBlur, corners: corners.anyPositive ? corners : nil))
            .background {
                RefinelBackgroundView(
                    value: props["bg"],
                    defaultColor: .clear,
                    colorScheme: activeColorScheme
                )
                .modifier(RefinelOptionalClipModifier(corners: corners.anyPositive ? corners : nil))
            }
        let clipped = Group {
            if RefinelRendererHelpers.isClipEnabled(props) {
                step3.clipShape(corners.shape)
            } else {
                step3
            }
        }
        let shadowed = clipped.modifier(
            RefinelShadowModifier(props: props, colorScheme: activeColorScheme, corners: corners)
        )
        let bordered = shadowed.modifier(
            RefinelEdgeBorderModifier(
                borders: borders,
                color: borderColor,
                style: borderStyle,
                corners: corners
            )
        )
        let identified = bordered.id(nodeId)
        if marginInsets.anyPositive {
            return AnyView(identified.padding(marginInsets.edgeInsets))
        } else if let margin, margin > 0 {
            return AnyView(identified.padding(margin))
        } else {
            return AnyView(identified)
        }
    }

    @ViewBuilder
    private func buttonLabelView(
        labelText: String,
        iconData: RefinelIconData?,
        iconSize: CGFloat,
        font: Font,
        fgColor: Color?,
        padding: CGFloat?,
        margin: CGFloat?,
        width: CGFloat?,
        height: CGFloat?,
        widthPercent: Double?,
        heightPercent: Double?,
        bgColor: Color?,
        radius: CGFloat,
        borderWidth: CGFloat?,
        borderColor: Color?,
        shadow: CGFloat?,
        props: [String: ResolvedPropValue] = [:]
    ) -> some View {
        let isItalic = boolValue(props["italic"]) ?? false
        let isTabularNums = boolValue(props["tabular-nums"]) ?? false
        let base = Group {
            if let iconData {
                if labelText.isEmpty {
                    RefinelVectorIcon(icon: iconData, size: iconSize, color: fgColor ?? Color.primary)
                } else {
                    HStack(spacing: 6) {
                        RefinelVectorIcon(icon: iconData, size: iconSize, color: fgColor ?? Color.primary)
                        Text(labelText)
                            .font(font)
                            .italic(isItalic)
                            .modifier(RefinelTabularNumsModifier(enabled: isTabularNums))
                    }
                    .foregroundStyle(fgColor ?? Color.primary)
                }
            } else {
                Text(labelText)
                    .font(font)
                    .italic(isItalic)
                    .modifier(RefinelTabularNumsModifier(enabled: isTabularNums))
                    .foregroundStyle(fgColor ?? Color.primary)
            }
        }

        let isIconOnly = iconData != nil && labelText.isEmpty
        let hasExplicitSize = !isRoot && (width != nil || height != nil)
        let defaultPadH: CGFloat = (isIconOnly && hasExplicitSize) ? 0 : (isIconOnly ? 10 : 16)
        let defaultPadV: CGFloat = (isIconOnly && hasExplicitSize) ? 0 : 10
        let padInsets = RefinelRendererHelpers.resolvedPaddingEdges(props, defaultH: defaultPadH, defaultV: defaultPadV)
        let padded = base.padding(padInsets.edgeInsets)

        let fill = RefinelRendererHelpers.resolvedAxisFill(
            props: props,
            isRoot: isRoot,
            parentFlexAxis: parentFlexAxis
        )
        let effectiveWidth = fill.flexFillW ? nil : width
        let effectiveHeight = fill.flexFillH ? nil : height
        let effectiveWidthPercent = fill.flexFillW ? nil : widthPercent
        let effectiveHeightPercent = fill.flexFillH ? nil : heightPercent

        let framedFixed = Group {
            if isRoot {
                padded.frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if effectiveWidth != nil || effectiveHeight != nil {
                padded.frame(width: effectiveWidth, height: effectiveHeight)
            } else {
                padded
            }
        }
        let framed = framedFixed
            .refinelPercentSize(
                widthPercent: effectiveWidthPercent,
                heightPercent: effectiveHeightPercent
            )
            .refinelSizeConstraints(
                minWidth: isRoot ? nil : numberValue(props["min-width"]),
                maxWidth: isRoot ? nil : numberValue(props["max-width"]),
                minHeight: isRoot ? nil : numberValue(props["min-height"]),
                maxHeight: isRoot ? nil : numberValue(props["max-height"]),
                minWidthPercent: isRoot ? nil : percentValue(props["min-width"]),
                maxWidthPercent: isRoot ? nil : percentValue(props["max-width"]),
                minHeightPercent: isRoot ? nil : percentValue(props["min-height"]),
                maxHeightPercent: isRoot ? nil : percentValue(props["max-height"]),
                widthFill: fill.widthFill,
                heightFill: fill.heightFill,
                aspectRatio: isRoot ? nil : positiveNumberValue(props["aspect-ratio"])
            )

        let buttonCorners = resolvedCornerRadii(resolvedProps, defaultRadius: radius)
        let buttonBorderStyle = RefinelRendererHelpers.resolveBorderStyle(resolvedProps["border-style"])
        let styled = framed
            .modifier(RefinelBackdropBlurModifier(radius: numberValue(resolvedProps["backdrop-blur"]) ?? 0))
            .background {
                RefinelBackgroundView(
                    value: resolvedProps["bg"],
                    defaultColor: .clear,
                    colorScheme: activeColorScheme
                )
            }
            .clipShape(buttonCorners.shape)
            .modifier(RefinelShadowModifier(props: resolvedProps, colorScheme: activeColorScheme, corners: buttonCorners))
        let bordered = styled.modifier(
            RefinelEdgeBorderModifier(
                borders: resolvedEdgeBorders(resolvedProps),
                color: borderColor ?? Color.primary,
                style: buttonBorderStyle,
                corners: buttonCorners
            )
        )
        bordered
    }

    private func boolValue(_ value: ResolvedPropValue?) -> Bool? {
        guard case .bool(let b) = value else { return nil }
        return b
    }

    private func resolvedLineHeight(_ value: ResolvedPropValue?, fontSize: CGFloat) -> CGFloat? {
        switch value {
        case .number(let n) where n > 0:
            return CGFloat(n)
        case .percent(let p) where p > 0:
            return fontSize * CGFloat(p / 100.0)
        default:
            return nil
        }
    }

    private func backgroundShapeStyle(_ value: ResolvedPropValue?) -> AnyShapeStyle {
        switch value {
        case .linearGradient(let angle, let stops) where stops.count >= 2:
            let rad = angle * .pi / 180.0
            let dx = sin(rad)
            let dy = -cos(rad)
            let start = UnitPoint(x: min(max(0.5 - 0.5 * dx, 0), 1), y: min(max(0.5 - 0.5 * dy, 0), 1))
            let end = UnitPoint(x: min(max(0.5 + 0.5 * dx, 0), 1), y: min(max(0.5 + 0.5 * dy, 0), 1))
            let gradStops = stops.map { stop in
                let hex = activeColorScheme == .dark ? stop.dark : stop.light
                return Gradient.Stop(
                    color: Color(refinelHex: hex) ?? Color.clear,
                    location: stop.position
                )
            }
            return AnyShapeStyle(LinearGradient(stops: gradStops, startPoint: start, endPoint: end))
        default:
            return AnyShapeStyle(colorValue(value) ?? Color.clear)
        }
    }

    private func resolvedCornerRadii(_ props: [String: ResolvedPropValue], defaultRadius: CGFloat) -> RefinelCornerRadii {
        let base = numberValue(props["radius"]) ?? defaultRadius
        let top = numberValue(props["radius-top"]) ?? base
        let bottom = numberValue(props["radius-bottom"]) ?? base
        return RefinelCornerRadii(
            topLeading: numberValue(props["radius-top-left"]) ?? top,
            topTrailing: numberValue(props["radius-top-right"]) ?? top,
            bottomTrailing: numberValue(props["radius-bottom-right"]) ?? bottom,
            bottomLeading: numberValue(props["radius-bottom-left"]) ?? bottom
        )
    }

    private func resolvedEdgeBorders(_ props: [String: ResolvedPropValue]) -> RefinelEdgeBorders {
        let base = numberValue(props["border"]) ?? 0
        return RefinelEdgeBorders(
            top: numberValue(props["border-top"]) ?? base,
            right: numberValue(props["border-right"]) ?? base,
            bottom: numberValue(props["border-bottom"]) ?? base,
            left: numberValue(props["border-left"]) ?? base
        )
    }

    private func buildRichAttributedString(
        parentProps: [String: ResolvedPropValue],
        children: [RenderNode],
        baseText: String,
        parentSize: CGFloat,
        parentFg: Color
    ) -> AttributedString {
        var out = AttributedString()
        if !baseText.isEmpty {
            out.append(AttributedString(baseText))
        }
        func appendChildren(_ nodes: [RenderNode]) {
            for child in nodes {
                if child.kind == "if" || child.kind == "for" {
                    appendChildren(child.children)
                    continue
                }
                guard child.kind == "span" else { continue }
                let sprops = applyPreviewOverrides
                    ? client.effectiveProps(for: child)
                    : Dictionary(uniqueKeysWithValues: child.props.map { ($0.name, $0.value) })
                let rawVal = stringValue(sprops["value"]) ?? ""
                let val = RefinelRendererHelpers.applyTextTransform(
                    rawVal,
                    props: sprops,
                    fallbackProps: parentProps
                )
                var seg = AttributedString(val)
                let segSize = numberValue(sprops["size"]) ?? parentSize
                let segFont = RefinelTypography.resolveFont(
                    fontProp: sprops["font"] ?? parentProps["font"],
                    size: segSize,
                    weightKeyword: keywordValue(sprops["weight"]) ?? keywordValue(parentProps["weight"]),
                    defaultWeight: "regular"
                )
                let segItalic = boolValue(sprops["italic"]) ?? (boolValue(parentProps["italic"]) ?? false)
                let segTabular = boolValue(sprops["tabular-nums"]) ?? (boolValue(parentProps["tabular-nums"]) ?? false)
                var effectiveSegFont = segFont
                if segItalic { effectiveSegFont = effectiveSegFont.italic() }
                if segTabular { effectiveSegFont = effectiveSegFont.monospacedDigit() }
                seg.font = effectiveSegFont
                var col = colorValue(sprops["color"]) ?? parentFg
                if let op = resolveOpacity(sprops["opacity"]) {
                    col = col.opacity(op)
                }
                seg.foregroundColor = col
                if let bg = colorValue(sprops["bg"]) {
                    seg.backgroundColor = bg
                }
                if let ls = numberValue(sprops["letter-spacing"]) {
                    seg.kern = ls
                }
                if boolValue(sprops["underline"]) == true {
                    seg.underlineStyle = .single
                }
                if boolValue(sprops["strikethrough"]) == true {
                    seg.strikethroughStyle = .single
                }
                out.append(seg)
            }
        }
        appendChildren(children)
        return out
    }

    private func resolveOpacity(_ value: ResolvedPropValue?) -> Double? {
        switch value {
        case .number(let n): return min(max(n, 0), 1)
        case .percent(let p): return min(max(p / 100.0, 0), 1)
        default: return nil
        }
    }

    // MARK: - Prop Value Converters

    private func stringValue(_ value: ResolvedPropValue?) -> String? {
        guard let value else { return nil }
        switch value {
        case .string(let s): return s
        case .number(let n): return "\(n)"
        case .bool(let b): return b ? "true" : "false"
        case .keyword(let k): return k
        case .stateBind(_, let v): return v
        case .icon(let name, _): return name
        case .asset(_, let path): return path
        case .stringList(let values): return values.joined(separator: ", ")
        case .percent, .color, .linearGradient, .radialGradient, .action: return nil
        }
    }

    private func iconDataValue(_ value: ResolvedPropValue?) -> RefinelIconData? {
        RefinelRendererHelpers.resolveIconData(value)
    }

    private func iconValue(_ value: ResolvedPropValue?) -> String? {
        iconDataValue(value)?.name
    }

    private func numberValue(_ value: ResolvedPropValue?) -> CGFloat? {
        guard case .number(let n) = value else { return nil }
        return CGFloat(n)
    }

    private func positiveNumberValue(_ value: ResolvedPropValue?) -> CGFloat? {
        guard let n = numberValue(value), n.isFinite, n > 0 else { return nil }
        return n
    }

    private func isFillValue(_ value: ResolvedPropValue?) -> Bool {
        keywordValue(value)?.lowercased() == "fill"
    }

    private func percentValue(_ value: ResolvedPropValue?) -> Double? {
        guard case .percent(let n) = value else { return nil }
        return n
    }

    private func keywordValue(_ value: ResolvedPropValue?) -> String? {
        switch value {
        case .keyword(let k):
            return k.hasPrefix(":") ? String(k.dropFirst()) : k
        case .string(let s):
            return s.hasPrefix(":") ? String(s.dropFirst()) : s
        default:
            return nil
        }
    }

    private func colorValue(_ value: ResolvedPropValue?) -> Color? {
        switch value {
        case .color(let light, let dark):
            let hex = activeColorScheme == .dark ? dark : light
            return Color(refinelHex: hex)
        case .string(let hex):
            return Color(refinelHex: hex)
        default:
            return nil
        }
    }

    private func actionValue(_ value: ResolvedPropValue?) -> (name: String, args: [RuntimeValue])? {
        guard case .action(let name, let args) = value else { return nil }
        return (name, args)
    }

    private func stateBindValue(_ value: ResolvedPropValue?) -> (stateName: String, value: String)? {
        guard case .stateBind(let stateName, let current) = value else { return nil }
        return (stateName, current)
    }

    private func horizontalAlignment(from keyword: String?) -> HorizontalAlignment {
        switch keyword?.lowercased() {
        case "center", "top", "bottom": return .center
        case "trailing", "right", "top-trailing", "right-top", "bottom-trailing", "right-bottom":
            return .trailing
        default: return .leading
        }
    }

    private func verticalAlignment(from keyword: String?) -> VerticalAlignment {
        switch keyword?.lowercased() {
        case "center", "leading", "left", "trailing", "right": return .center
        case "bottom", "bottom-leading", "left-bottom", "bottom-trailing", "right-bottom":
            return .bottom
        default: return .top
        }
    }

    private func textAlignment(from keyword: String?) -> TextAlignment {
        switch keyword?.lowercased() {
        case "center": return .center
        case "trailing", "right": return .trailing
        default: return .leading
        }
    }

    private func boxAlignment(from keyword: String?) -> Alignment {
        switch keyword?.lowercased() {
        case "center": return .center
        case "leading", "left": return .leading
        case "trailing", "right": return .trailing
        case "top": return .top
        case "bottom": return .bottom
        case "top-leading", "left-top": return .topLeading
        case "top-trailing", "right-top": return .topTrailing
        case "bottom-leading", "left-bottom": return .bottomLeading
        case "bottom-trailing", "right-bottom": return .bottomTrailing
        default: return .topLeading
        }
    }
}

// MARK: - Live TextField View

private struct RefinelTextFieldView: View {
    let placeholder: String
    let stateName: String?
    let externalValue: String
    let font: Font
    let fgColor: Color?
    let align: TextAlignment?
    let paddingInsets: EdgeInsets
    let marginInsets: EdgeInsets
    let width: CGFloat?
    let height: CGFloat?
    let widthPercent: Double?
    let heightPercent: Double?
    let widthFill: Bool
    let heightFill: Bool
    let bgColor: Color?
    let radius: CGFloat?
    let borderWidth: CGFloat?
    let borderColor: Color?
    let shadow: CGFloat?
    let isRoot: Bool
    let disabled: Bool
    let isItalic: Bool
    let isTabularNums: Bool
    let submitLabel: SubmitLabel
    let maxLength: Int?
    let keyboardTypeProp: ResolvedPropValue?
    let props: [String: ResolvedPropValue]
    let colorScheme: ColorScheme
    let onSetState: (String, RuntimeValue) -> Void
    let onSubmit: (() -> Void)?

    @State private var localText: String
    @State private var lastSentText: String
    @State private var pendingEchoValues: [String] = []

    init(
        placeholder: String,
        stateName: String?,
        externalValue: String,
        font: Font,
        fgColor: Color?,
        align: TextAlignment?,
        paddingInsets: EdgeInsets,
        marginInsets: EdgeInsets,
        width: CGFloat?,
        height: CGFloat?,
        widthPercent: Double?,
        heightPercent: Double?,
        widthFill: Bool = false,
        heightFill: Bool = false,
        bgColor: Color?,
        radius: CGFloat?,
        borderWidth: CGFloat?,
        borderColor: Color?,
        shadow: CGFloat?,
        isRoot: Bool,
        disabled: Bool,
        isItalic: Bool,
        isTabularNums: Bool,
        submitLabel: SubmitLabel,
        maxLength: Int?,
        keyboardTypeProp: ResolvedPropValue?,
        props: [String: ResolvedPropValue],
        colorScheme: ColorScheme,
        onSetState: @escaping (String, RuntimeValue) -> Void,
        onSubmit: (() -> Void)?
    ) {
        self.placeholder = placeholder
        self.stateName = stateName
        self.externalValue = externalValue
        self.font = font
        self.fgColor = fgColor
        self.align = align
        self.paddingInsets = paddingInsets
        self.marginInsets = marginInsets
        self.width = width
        self.height = height
        self.widthPercent = widthPercent
        self.heightPercent = heightPercent
        self.widthFill = widthFill
        self.heightFill = heightFill
        self.bgColor = bgColor
        self.radius = radius
        self.borderWidth = borderWidth
        self.borderColor = borderColor
        self.shadow = shadow
        self.isRoot = isRoot
        self.disabled = disabled
        self.isItalic = isItalic
        self.isTabularNums = isTabularNums
        self.submitLabel = submitLabel
        self.maxLength = maxLength
        self.keyboardTypeProp = keyboardTypeProp
        self.props = props
        self.colorScheme = colorScheme
        self.onSetState = onSetState
        self.onSubmit = onSubmit
        _localText = State(initialValue: externalValue)
        _lastSentText = State(initialValue: externalValue)
    }

    var body: some View {
        let corners = RefinelRendererHelpers.resolvedCornerRadii(props, defaultRadius: radius ?? 0)
        let borders = RefinelRendererHelpers.resolvedEdgeBorders(props)
        let borderStyle = RefinelRendererHelpers.resolveBorderStyle(props["border-style"])

        let effectiveField = Group {
            if let align {
                TextField(placeholder, text: $localText)
                    .textFieldStyle(.plain)
                    .font(font)
                    .italic(isItalic)
                    .modifier(RefinelTabularNumsModifier(enabled: isTabularNums))
                    .foregroundStyle(fgColor ?? Color.primary)
                    .multilineTextAlignment(align)
            } else {
                TextField(placeholder, text: $localText)
                    .textFieldStyle(.plain)
                    .font(font)
                    .italic(isItalic)
                    .modifier(RefinelTabularNumsModifier(enabled: isTabularNums))
                    .foregroundStyle(fgColor ?? Color.primary)
            }
        }
        .submitLabel(submitLabel)
        .modifier(RefinelKeyboardTypeModifier(prop: keyboardTypeProp))
        .disabled(disabled)
        .onSubmit {
            onSubmit?()
        }

        let padded = effectiveField.padding(paddingInsets)

        let framedFixed = Group {
            if isRoot {
                padded.frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if width != nil || height != nil {
                padded.frame(width: width, height: height)
            } else {
                padded
            }
        }
        let framed = framedFixed
            .refinelPercentSize(
                widthPercent: widthPercent,
                heightPercent: heightPercent
            )
            .refinelSizeConstraints(
                minWidth: isRoot ? nil : RefinelRendererHelpers.numberValue(props["min-width"]),
                maxWidth: isRoot ? nil : RefinelRendererHelpers.numberValue(props["max-width"]),
                minHeight: isRoot ? nil : RefinelRendererHelpers.numberValue(props["min-height"]),
                maxHeight: isRoot ? nil : RefinelRendererHelpers.numberValue(props["max-height"]),
                minWidthPercent: isRoot ? nil : RefinelRendererHelpers.percentValue(props["min-width"]),
                maxWidthPercent: isRoot ? nil : RefinelRendererHelpers.percentValue(props["max-width"]),
                minHeightPercent: isRoot ? nil : RefinelRendererHelpers.percentValue(props["min-height"]),
                maxHeightPercent: isRoot ? nil : RefinelRendererHelpers.percentValue(props["max-height"]),
                widthFill: widthFill,
                heightFill: heightFill,
                aspectRatio: isRoot ? nil : RefinelRendererHelpers.positiveNumberValue(props["aspect-ratio"])
            )

        let backgrounded = framed.background {
            RefinelBackgroundView(
                value: props["bg"],
                defaultColor: bgColor ?? .clear,
                colorScheme: colorScheme
            )
            .modifier(RefinelOptionalClipModifier(corners: corners.anyPositive ? corners : nil))
        }
        let clipped = Group {
            let shouldClip: Bool = {
                if case .bool(let b) = props["clip"] { return b }
                return true
            }()
            if shouldClip {
                backgrounded.clipShape(corners.shape)
            } else {
                backgrounded
            }
        }
        let shadowed = clipped.modifier(RefinelShadowModifier(props: props, colorScheme: colorScheme, corners: corners))
        let bordered = shadowed.modifier(
            RefinelEdgeBorderModifier(
                borders: borders,
                color: borderColor ?? Color.primary,
                style: borderStyle,
                corners: corners
            )
        )
        let spaced = bordered
            .opacity(disabled ? 0.5 : 1.0)
            .padding(marginInsets)

        spaced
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

// MARK: - Element Shadow

private extension View {
    @ViewBuilder
    func refinelElementShadow(_ strength: CGFloat?) -> some View {
        if let strength, strength > 0 {
            let alpha = Double(min(max(strength / 100, 0), 1))
            self.shadow(color: Color.black.opacity(alpha), radius: 12, x: 0, y: 4)
        } else {
            self
        }
    }
}


/// Drives live preview motion with the same keyframe timeline, per-segment cubic-bezier easing,
/// delay, and loop semantics as the reference runtime.
struct RefinelNodeMotion: ViewModifier {
    let spec: RefinelAnimationSpec?
    let replayToken: Int
    let triggered: Bool
    @State private var startDate = Date()
    @State private var startedSpec: RefinelAnimationSpec?
    @State private var isFinished = false
    @State private var finishTask: Task<Void, Never>?

    init(props: [String: ResolvedPropValue], replayToken: Int = 0) {
        self.spec = RefinelAnimationSpec(resolvedProps: props)
        self.replayToken = replayToken
        self.triggered = props["animate-on"] != nil
    }

    func body(content: Content) -> some View {
        let idleTriggered = triggered && startedSpec != spec
        Group {
            if let spec {
                TimelineView(.animation(minimumInterval: 1.0 / 60.0, paused: isFinished || idleTriggered)) { context in
                    let frame = frame(for: spec, at: context.date)
                    content
                        .opacity(frame.opacity)
                        .scaleEffect(frame.scale)
                        .rotationEffect(.degrees(frame.rotationDeg))
                        .offset(x: CGFloat(frame.translateX), y: CGFloat(frame.translateY))
                }
            } else {
                content
            }
        }
        .onAppear {
            if !triggered || replayToken > 0 {
                restart(for: spec)
            }
        }
        .onChange(of: spec) { _, newSpec in restart(for: newSpec) }
        .onChange(of: replayToken) { _, _ in restart(for: spec) }
        .onDisappear {
            finishTask?.cancel()
            finishTask = nil
        }
    }

    private func frame(for spec: RefinelAnimationSpec, at date: Date) -> RefinelAnimationFrame {
        let elapsedMs: Double
        if startedSpec == spec {
            elapsedMs = isFinished
                ? spec.delayMs + max(spec.durationMs, 1.0)
                : max(0.0, date.timeIntervalSince(startDate) * 1000.0)
        } else {
            if triggered {
                return spec.restingFrame
            }
            elapsedMs = 0.0
        }
        return spec.evaluate(elapsedMs: elapsedMs)
    }

    private func restart(for spec: RefinelAnimationSpec?) {
        finishTask?.cancel()
        finishTask = nil
        guard let spec else {
            startedSpec = nil
            isFinished = false
            return
        }
        startedSpec = spec
        startDate = Date()
        isFinished = false
        guard spec.loopMode == .once else { return }
        let totalMs = spec.delayMs + max(spec.durationMs, 1.0)
        guard totalMs.isFinite, totalMs > 0 else { return }
        // Cap at a duration whose nanosecond representation fits safely in UInt64.
        let clampedMs = min(totalMs, Double(UInt64.max / 2_000_000))
        let nanoseconds = UInt64(clampedMs * 1_000_000.0)
        finishTask = Task { @MainActor in
            try? await Task.sleep(nanoseconds: nanoseconds)
            guard !Task.isCancelled else { return }
            isFinished = true
        }
    }
}

private struct RefinelDevFlowLayout: Layout {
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

struct RefinelCornerRadii {
    let topLeading: CGFloat
    let topTrailing: CGFloat
    let bottomTrailing: CGFloat
    let bottomLeading: CGFloat

    var anyPositive: Bool {
        topLeading > 0 || topTrailing > 0 || bottomTrailing > 0 || bottomLeading > 0
    }

    var shape: UnevenRoundedRectangle {
        UnevenRoundedRectangle(
            topLeadingRadius: topLeading,
            bottomLeadingRadius: bottomLeading,
            bottomTrailingRadius: bottomTrailing,
            topTrailingRadius: topTrailing,
            style: .continuous
        )
    }
}

struct RefinelEdgeBorders {
    let top: CGFloat
    let right: CGFloat
    let bottom: CGFloat
    let left: CGFloat

    var anyPositive: Bool {
        top > 0 || right > 0 || bottom > 0 || left > 0
    }

    var isUniform: Bool {
        abs(top - right) < 0.001 && abs(top - bottom) < 0.001 && abs(top - left) < 0.001
    }
}

private struct RefinelOptionalClipModifier: ViewModifier {
    let corners: RefinelCornerRadii?

    @ViewBuilder
    func body(content: Content) -> some View {
        if let corners {
            content.clipShape(corners.shape)
        } else {
            content
        }
    }
}

private struct RefinelBackdropBlurModifier: ViewModifier {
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

struct RefinelEdgeBorderModifier: ViewModifier {
    let borders: RefinelEdgeBorders
    let color: Color
    var style: RefinelBorderStyle = .solid
    let corners: RefinelCornerRadii

    @ViewBuilder
    func body(content: Content) -> some View {
        if !borders.anyPositive {
            content
        } else if borders.isUniform {
            if style == .solid {
                content.overlay(corners.shape.strokeBorder(color, lineWidth: borders.top))
            } else {
                content.overlay(
                    corners.shape.strokeBorder(
                        color,
                        style: RefinelRendererHelpers.strokeStyle(width: borders.top, style: style)
                    )
                )
            }
        } else {
            content.overlay {
                GeometryReader { proxy in
                    let w = proxy.size.width
                    let h = proxy.size.height
                    if RefinelRendererHelpers.isCircularCornerRadii(corners: corners, size: proxy.size) {
                        let segments = RefinelRendererHelpers.circularArcSegments(borders: borders)
                        let cx = w / 2
                        let cy = h / 2
                        let baseR = max(0, min(w, h) / 2)
                        ZStack {
                            ForEach(Array(segments.enumerated()), id: \.offset) { _, seg in
                                let insetR = max(0, baseR - seg.width / 2)
                                Path { path in
                                    path.addArc(
                                        center: CGPoint(x: cx, y: cy),
                                        radius: insetR,
                                        startAngle: .degrees(seg.startDegrees),
                                        endAngle: .degrees(seg.endDegrees),
                                        clockwise: false
                                    )
                                }
                                .stroke(
                                    color,
                                    style: style == .solid
                                        ? StrokeStyle(lineWidth: seg.width, lineCap: .round)
                                        : RefinelRendererHelpers.strokeStyle(width: seg.width, style: style)
                                )
                            }
                        }
                    } else if style == .solid {
                        ZStack {
                            if borders.top > 0 {
                                Rectangle().fill(color).frame(width: w, height: borders.top)
                                    .position(x: w / 2, y: borders.top / 2)
                            }
                            if borders.bottom > 0 {
                                Rectangle().fill(color).frame(width: w, height: borders.bottom)
                                    .position(x: w / 2, y: max(0, h - borders.bottom / 2))
                            }
                            if borders.left > 0 {
                                Rectangle().fill(color).frame(width: borders.left, height: h)
                                    .position(x: borders.left / 2, y: h / 2)
                            }
                            if borders.right > 0 {
                                Rectangle().fill(color).frame(width: borders.right, height: h)
                                    .position(x: max(0, w - borders.right / 2), y: h / 2)
                            }
                        }
                    } else {
                        ZStack {
                            if borders.top > 0 {
                                Path { path in
                                    let y = borders.top / 2
                                    path.move(to: CGPoint(x: 0, y: y))
                                    path.addLine(to: CGPoint(x: w, y: y))
                                }
                                .stroke(color, style: RefinelRendererHelpers.strokeStyle(width: borders.top, style: style))
                            }
                            if borders.bottom > 0 {
                                Path { path in
                                    let y = max(0, h - borders.bottom / 2)
                                    path.move(to: CGPoint(x: 0, y: y))
                                    path.addLine(to: CGPoint(x: w, y: y))
                                }
                                .stroke(color, style: RefinelRendererHelpers.strokeStyle(width: borders.bottom, style: style))
                            }
                            if borders.left > 0 {
                                Path { path in
                                    let x = borders.left / 2
                                    path.move(to: CGPoint(x: x, y: 0))
                                    path.addLine(to: CGPoint(x: x, y: h))
                                }
                                .stroke(color, style: RefinelRendererHelpers.strokeStyle(width: borders.left, style: style))
                            }
                            if borders.right > 0 {
                                Path { path in
                                    let x = max(0, w - borders.right / 2)
                                    path.move(to: CGPoint(x: x, y: 0))
                                    path.addLine(to: CGPoint(x: x, y: h))
                                }
                                .stroke(color, style: RefinelRendererHelpers.strokeStyle(width: borders.right, style: style))
                            }
                        }
                    }
                }
                .allowsHitTesting(false)
            }
        }
    }
}

private struct RefinelVisualEffectsModifier: ViewModifier {
    let props: [String: ResolvedPropValue]

    private var blurRadius: CGFloat {
        if case .number(let n) = props["blur"], n > 0 { return CGFloat(n) }
        return 0
    }

    private var staticOpacity: Double {
        switch props["opacity"] {
        case .number(let n): return min(max(n, 0), 1)
        case .percent(let p): return min(max(p / 100.0, 0), 1)
        default: return 1.0
        }
    }

    private var staticScale: CGFloat {
        switch props["scale"] {
        case .number(let n): return CGFloat(max(n, 0))
        case .percent(let p): return CGFloat(max(p / 100.0, 0))
        default: return 1.0
        }
    }

    private var staticRotate: Double {
        if case .number(let n) = props["rotate"] { return n }
        return 0
    }

    private var staticOffset: CGSize {
        RefinelRendererHelpers.resolvedOffset(props)
    }

    @ViewBuilder
    func body(content: Content) -> some View {
        let blurred = Group {
            if blurRadius > 0 {
                content.blur(radius: blurRadius)
            } else {
                content
            }
        }
        let faded = Group {
            if abs(staticOpacity - 1.0) > 0.0001 {
                blurred.opacity(staticOpacity)
            } else {
                blurred
            }
        }
        let scaled = Group {
            if abs(staticScale - 1.0) > 0.0001 {
                faded.scaleEffect(staticScale)
            } else {
                faded
            }
        }
        let rotated = Group {
            if abs(staticRotate) > 0.0001 {
                scaled.rotationEffect(.degrees(staticRotate))
            } else {
                scaled
            }
        }
        if abs(staticOffset.width) > 0.0001 || abs(staticOffset.height) > 0.0001 {
            rotated.offset(x: staticOffset.width, y: staticOffset.height)
        } else {
            rotated
        }
    }
}

private struct RefinelInteractionTrackModifier: ViewModifier {
    let nodeId: String
    let tracksHover: Bool
    let tracksPress: Bool
    let tracksFocus: Bool
    let client: RefinelDevClient
    @FocusState private var isFocused: Bool

    @ViewBuilder
    func body(content: Content) -> some View {
        let hovered = Group {
            if tracksHover {
                content.onHover { hovering in
                    client.setNodeHovered(nodeId, active: hovering)
                }
            } else {
                content
            }
        }
        let pressed = Group {
            if tracksPress {
                hovered.simultaneousGesture(
                    DragGesture(minimumDistance: 0)
                        .onChanged { _ in client.setNodePressed(nodeId, active: true) }
                        .onEnded { _ in client.setNodePressed(nodeId, active: false) }
                )
            } else {
                hovered
            }
        }
        if tracksFocus {
            pressed
                .focused($isFocused)
                .onChange(of: isFocused) { _, next in
                    client.setNodeFocused(nodeId, active: next)
                }
        } else {
            pressed
        }
    }
}

// MARK: - Hoisted Zero-Footprint Alerts, Accessibility, ZIndex & Helpers

struct RefinelTabularNumsModifier: ViewModifier {
    let enabled: Bool

    @ViewBuilder
    func body(content: Content) -> some View {
        if enabled {
            content.monospacedDigit()
        } else {
            content
        }
    }
}

private struct RefinelAccessibilityModifier: ViewModifier {
    let props: [String: ResolvedPropValue]

    private var isHidden: Bool {
        if case .bool(let b) = props["a11y-hidden"] { return b }
        return false
    }

    private var label: String? {
        if case .string(let s) = props["a11y-label"], !s.isEmpty { return s }
        return nil
    }

    private var roleTrait: AccessibilityTraits? {
        let raw: String?
        switch props["a11y-role"] {
        case .keyword(let k): raw = k
        case .string(let s): raw = s
        default: raw = nil
        }
        switch RefinelTypography.normalizeKeyword(raw)?.lowercased() {
        case "header": return .isHeader
        case "button": return .isButton
        case "image": return .isImage
        default: return nil
        }
    }

    @ViewBuilder
    func body(content: Content) -> some View {
        let withHidden = Group {
            if isHidden {
                content.accessibilityHidden(true)
            } else {
                content
            }
        }
        let withLabel = Group {
            if let label {
                withHidden.accessibilityLabel(label)
            } else {
                withHidden
            }
        }
        if let roleTrait {
            withLabel.accessibilityAddTraits(roleTrait)
        } else {
            withLabel
        }
    }
}

private struct RefinelAlertOverlayHost: View {
    let root: RenderNode
    let client: RefinelDevClient
    let applyPreviewOverrides: Bool
    let onInvokeAction: ((String, [RuntimeValue]) -> Void)?
    let onSetState: ((String, RuntimeValue) -> Void)?

    var body: some View {
        let alerts = RefinelRendererHelpers.collectAlertNodes(root)
        ZStack {
            ForEach(alerts) { alertNode in
                RefinelAlertHostItem(
                    node: alertNode,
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

private struct RefinelAlertHostItem: View {
    let node: RenderNode
    let client: RefinelDevClient
    let applyPreviewOverrides: Bool
    let onInvokeAction: ((String, [RuntimeValue]) -> Void)?
    let onSetState: ((String, RuntimeValue) -> Void)?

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

    var body: some View {
        let p = props
        let bound: (stateName: String, value: String)? = {
            if case .stateBind(let s, let v) = p["bind"] { return (s, v) }
            return nil
        }()
        let isOpen = bound?.value == "true"
        let title: String = {
            if case .string(let s) = p["title"] { return s }
            return ""
        }()
        let message: String? = {
            if case .string(let s) = p["message"], !s.isEmpty { return s }
            return nil
        }()
        let confirmLabel: String = {
            if case .string(let s) = p["confirm-label"], !s.isEmpty { return s }
            return "OK"
        }()
        let cancelLabel: String? = {
            if case .string(let s) = p["cancel-label"], !s.isEmpty { return s }
            return nil
        }()
        let onConfirm: (name: String, args: [RuntimeValue])? = {
            if case .action(let name, let args) = p["on-confirm"] { return (name, args) }
            return nil
        }()
        let onDismiss: (name: String, args: [RuntimeValue])? = {
            if case .action(let name, let args) = p["on-dismiss"] { return (name, args) }
            return nil
        }()

        Color.clear
            .frame(width: 0, height: 0)
            .allowsHitTesting(false)
            .alert(
                title,
                isPresented: Binding<Bool>(
                    get: { isOpen },
                    set: { next in
                        if !next, let name = bound?.stateName, isOpen {
                            triggerSetState(name: name, value: .bool(false))
                        }
                    }
                )
            ) {
                Button(confirmLabel) {
                    if let name = bound?.stateName {
                        triggerSetState(name: name, value: .bool(false))
                    }
                    if let onConfirm {
                        triggerAction(onConfirm.name, args: onConfirm.args)
                    }
                }
                if let cancelLabel {
                    Button(cancelLabel, role: .cancel) {
                        if let name = bound?.stateName {
                            triggerSetState(name: name, value: .bool(false))
                        }
                        if let onDismiss {
                            triggerAction(onDismiss.name, args: onDismiss.args)
                        }
                    }
                }
            } message: {
                if let message {
                    Text(message)
                }
            }
    }
}

public struct RefinelSpacingInsets: Equatable, Sendable {
    public let top: CGFloat
    public let right: CGFloat
    public let bottom: CGFloat
    public let left: CGFloat

    public init(top: CGFloat, right: CGFloat, bottom: CGFloat, left: CGFloat) {
        self.top = top
        self.right = right
        self.bottom = bottom
        self.left = left
    }

    public var anyPositive: Bool {
        top > 0 || right > 0 || bottom > 0 || left > 0
    }

    public var edgeInsets: EdgeInsets {
        EdgeInsets(top: top, leading: left, bottom: bottom, trailing: right)
    }
}

public struct RefinelAxisFill: Equatable, Sendable {
    public let widthFill: Bool
    public let heightFill: Bool
    public let flexFillW: Bool
    public let flexFillH: Bool

    public init(
        widthFill: Bool,
        heightFill: Bool,
        flexFillW: Bool = false,
        flexFillH: Bool = false
    ) {
        self.widthFill = widthFill
        self.heightFill = heightFill
        self.flexFillW = flexFillW
        self.flexFillH = flexFillH
    }
}

public enum RefinelRendererHelpers {
    public static func hasPositiveFlex(_ props: [String: ResolvedPropValue]) -> Bool {
        guard let flex = numberValue(props["flex"]) else { return false }
        return flex.isFinite && flex > 0
    }

    public static func isFillValue(_ value: ResolvedPropValue?) -> Bool {
        keywordValue(value)?.lowercased() == "fill"
    }

    public static func resolvedAxisFill(
        props: [String: ResolvedPropValue],
        isRoot: Bool,
        parentFlexAxis: Axis?,
        defaultFillWidth: Bool = false
    ) -> RefinelAxisFill {
        guard !isRoot else {
            return RefinelAxisFill(widthFill: false, heightFill: false)
        }
        let positiveFlex = hasPositiveFlex(props)
        let flexFillW = parentFlexAxis == .horizontal && positiveFlex
        let flexFillH = parentFlexAxis == .vertical && positiveFlex
        let hasExplicitWidth = numberValue(props["width"]) != nil || percentValue(props["width"]) != nil
        let widthFill = flexFillW
            || isFillValue(props["width"])
            || (defaultFillWidth && !hasExplicitWidth)
        let heightFill = flexFillH || isFillValue(props["height"])
        return RefinelAxisFill(
            widthFill: widthFill,
            heightFill: heightFill,
            flexFillW: flexFillW,
            flexFillH: flexFillH
        )
    }

    public static func resolvedZIndex(_ props: [String: ResolvedPropValue]) -> Double {
        if case .number(let z) = props["z-index"], z.isFinite {
            return z
        }
        return 0
    }

    public static func isOverlayKind(_ kind: String) -> Bool {
        kind == "alert" || kind == "sheet" || kind == "dialog"
    }

    public static func filterNonAlertChildren(_ children: [RenderNode]) -> [RenderNode] {
        children.filter { $0.kind != "alert" }
    }

    public static func filterLayoutChildren(_ children: [RenderNode]) -> [RenderNode] {
        children.filter { !isOverlayKind($0.kind) }
    }

    public static func collectAlertNodes(_ root: RenderNode) -> [RenderNode] {
        var out: [RenderNode] = []
        func walk(_ current: RenderNode) {
            if current.kind == "alert" {
                out.append(current)
                return
            }
            if current.kind == "sheet" || current.kind == "dialog" {
                return
            }
            for child in current.children {
                walk(child)
            }
        }
        walk(root)
        return out
    }

    public static func collectSheetNodes(_ root: RenderNode) -> [RenderNode] {
        var out: [RenderNode] = []
        func walk(_ current: RenderNode) {
            if current.kind == "sheet" {
                out.append(current)
                return
            }
            if current.kind == "alert" || current.kind == "dialog" {
                return
            }
            for child in current.children {
                walk(child)
            }
        }
        walk(root)
        return out
    }

    public static func collectDialogNodes(_ root: RenderNode) -> [RenderNode] {
        var out: [RenderNode] = []
        func walk(_ current: RenderNode) {
            if current.kind == "dialog" {
                out.append(current)
                return
            }
            if current.kind == "alert" || current.kind == "sheet" {
                return
            }
            for child in current.children {
                walk(child)
            }
        }
        walk(root)
        return out
    }

    public static func hasAnyOpenSheet(
        in root: RenderNode,
        effectiveProps: (RenderNode) -> [String: ResolvedPropValue] = { node in
            Dictionary(uniqueKeysWithValues: node.props.map { ($0.name, $0.value) })
        }
    ) -> Bool {
        collectSheetNodes(root).contains { sheet in
            if case .stateBind(_, let val) = effectiveProps(sheet)["bind"] {
                return val == "true"
            }
            return false
        }
    }

    public static func hasAnyOpenDialog(
        in root: RenderNode,
        effectiveProps: (RenderNode) -> [String: ResolvedPropValue] = { node in
            Dictionary(uniqueKeysWithValues: node.props.map { ($0.name, $0.value) })
        }
    ) -> Bool {
        collectDialogNodes(root).contains { dialog in
            if case .stateBind(_, let val) = effectiveProps(dialog)["bind"] {
                return val == "true"
            }
            return false
        }
    }

    /// Guards the screen-root dialog overlay when a sheet is open so dialogs host
    /// inside the presented sheet's `.overlay` (strict `sheet < dialog` z-order, A1).
    public static func shouldHostDialogAtRoot(
        in root: RenderNode,
        effectiveProps: (RenderNode) -> [String: ResolvedPropValue] = { node in
            Dictionary(uniqueKeysWithValues: node.props.map { ($0.name, $0.value) })
        }
    ) -> Bool {
        !hasAnyOpenSheet(in: root, effectiveProps: effectiveProps)
    }

    public static func adaptiveNeutralSurface(for colorScheme: ColorScheme) -> Color {
        Color(refinelHex: colorScheme == .dark ? "#1C1C1E" : "#FFFFFF") ?? .white
    }

    public static func radialGradientEndRadius(width: CGFloat, height: CGFloat) -> CGFloat {
        min(width, height) / 2.0
    }

    public static func resolvedGradientStops(
        _ stops: [ResolvedGradientStop],
        colorScheme: ColorScheme
    ) -> [Gradient.Stop] {
        stops.map { stop in
            let hex = colorScheme == .dark ? stop.dark : stop.light
            return Gradient.Stop(
                color: Color(refinelHex: hex) ?? Color.clear,
                location: stop.position
            )
        }
    }

    public static func resolveBorderStyle(_ prop: ResolvedPropValue?) -> RefinelBorderStyle {
        switch keywordValue(prop)?.lowercased() {
        case "dashed": return .dashed
        case "dotted": return .dotted
        default: return .solid
        }
    }

    public static func strokeStyle(width: CGFloat, style: RefinelBorderStyle) -> StrokeStyle {
        switch style {
        case .solid:
            return StrokeStyle(lineWidth: width)
        case .dashed:
            return StrokeStyle(
                lineWidth: width,
                lineCap: .butt,
                dash: [max(width * 4, 6), max(width * 3, 4)]
            )
        case .dotted:
            return StrokeStyle(
                lineWidth: width,
                lineCap: .round,
                dash: [0.01, max(width * 2.5, 4)]
            )
        }
    }

    public static func hasStructuredShadow(_ props: [String: ResolvedPropValue]) -> Bool {
        props["shadow-color"] != nil
            || props["shadow-x"] != nil
            || props["shadow-y"] != nil
            || props["shadow-blur"] != nil
            || props["shadow-spread"] != nil
    }

    public static func isClipEnabled(_ props: [String: ResolvedPropValue]) -> Bool {
        if case .bool(true) = props["clip"] { return true }
        return false
    }

    public static func resolvedOffset(_ props: [String: ResolvedPropValue]) -> CGSize {
        let x = numberValue(props["offset-x"]) ?? 0
        let y = numberValue(props["offset-y"]) ?? 0
        return CGSize(width: x, height: y)
    }

    public static func resolveOpacityValue(_ value: ResolvedPropValue?) -> Double? {
        switch value {
        case .number(let n): return min(max(n, 0), 1)
        case .percent(let p): return min(max(p / 100.0, 0), 1)
        default: return nil
        }
    }

    public static func resolveIconData(_ value: ResolvedPropValue?) -> RefinelIconData? {
        switch value {
        case .icon(let name, let shapes):
            return RefinelIconData(name: RefinelIcons.normalize(name), shapes: shapes)
        case .keyword(let kw):
            let trimmed = kw.trimmingCharacters(in: .whitespacesAndNewlines)
            if trimmed.hasPrefix(":icon/") || trimmed.hasPrefix("icon/") {
                return RefinelIconData(name: RefinelIcons.normalize(trimmed))
            }
            return nil
        default:
            return nil
        }
    }

    public static func applyTextTransform(
        _ text: String,
        props: [String: ResolvedPropValue],
        fallbackProps: [String: ResolvedPropValue]? = nil
    ) -> String {
        let mode = keywordValue(props["text-transform"])
            ?? fallbackProps.flatMap { keywordValue($0["text-transform"]) }
        guard let mode else { return text }
        return refinelApplyTextTransform(text, mode)
    }

    public static func resolveIgnoresSafeAreaEdges(_ prop: ResolvedPropValue?) -> Edge.Set? {
        switch prop {
        case .bool(true):
            return .all
        case .bool(false):
            return nil
        case .keyword(let kw), .string(let kw):
            switch RefinelTypography.normalizeKeyword(kw)?.lowercased() {
            case "all": return .all
            case "top": return .top
            case "bottom": return .bottom
            case "horizontal": return .horizontal
            case "vertical": return .vertical
            default: return nil
            }
        default:
            return nil
        }
    }

    public static func resolveTransitionAnimation(props: [String: ResolvedPropValue]) -> Animation? {
        guard let durMs = numberValue(props["transition-duration"]), durMs.isFinite, durMs > 0 else {
            return nil
        }
        let durSec = Double(durMs) / 1000.0
        let easingRaw: String? = {
            switch props["transition-easing"] {
            case .keyword(let kw), .string(let kw): return kw
            default: return nil
            }
        }()
        if let easingRaw {
            if let named = RefinelAnimationEasing(keyword: easingRaw) {
                if named == .linear {
                    return .linear(duration: durSec)
                }
                let b = named.bezier
                return .timingCurve(b.x1, b.y1, b.x2, b.y2, duration: durSec)
            }
            if let custom = try? RefinelCubicBezier.parse(easingRaw) {
                return .timingCurve(custom.x1, custom.y1, custom.x2, custom.y2, duration: durSec)
            }
        }
        let fallback = RefinelAnimationEasing.easeOut.bezier
        return .timingCurve(fallback.x1, fallback.y1, fallback.x2, fallback.y2, duration: durSec)
    }

    public static func resolvedStructuredShadowColor(
        _ props: [String: ResolvedPropValue],
        colorScheme: ColorScheme
    ) -> Color {
        if let explicit = colorValue(props["shadow-color"], colorScheme: colorScheme) {
            return explicit
        }
        if let legacy = numberValue(props["shadow"]), legacy > 0 {
            let alpha = Double(min(max(legacy / 100.0, 0), 1))
            return Color.black.opacity(alpha)
        }
        return Color.black.opacity(0.20)
    }

    public static func resolveLayoutDirection(_ prop: ResolvedPropValue?) -> LayoutDirection? {
        switch keywordValue(prop)?.lowercased() {
        case "ltr": return .leftToRight
        case "rtl": return .rightToLeft
        default: return nil
        }
    }

    public static func resolveKeyboardTypeKind(_ prop: ResolvedPropValue?) -> RefinelKeyboardTypeKind {
        switch keywordValue(prop)?.lowercased() {
        case "email": return .email
        case "number": return .number
        case "decimal": return .decimal
        case "phone": return .phone
        case "url": return .url
        default: return .default
        }
    }

    #if os(iOS)
    public static func resolveUIKeyboardType(_ prop: ResolvedPropValue?) -> UIKeyboardType {
        switch resolveKeyboardTypeKind(prop) {
        case .default: return .default
        case .email: return .emailAddress
        case .number: return .numberPad
        case .decimal: return .decimalPad
        case .phone: return .phonePad
        case .url: return .URL
        }
    }
    #endif

    public static func truncateUnicodeScalars(_ text: String, maxLength: Int) -> String {
        let limit = max(0, maxLength)
        return String(String.UnicodeScalarView(text.unicodeScalars.prefix(limit)))
    }

    public static func resolvedMaxLength(_ prop: ResolvedPropValue?) -> Int? {
        guard case .number(let n) = prop, n.isFinite, n >= 0 else { return nil }
        return Int(n.rounded(.towardZero))
    }

    public static let ifScaleTransitionScale: CGFloat = 0.85

    public static func resolveIfTransition(_ prop: ResolvedPropValue?) -> AnyTransition? {
        switch keywordValue(prop)?.lowercased() {
        case "fade":
            return .opacity
        case "scale":
            return .scale(scale: ifScaleTransitionScale).combined(with: .opacity)
        case "slide-up":
            return .move(edge: .bottom).combined(with: .opacity)
        case "slide-down":
            return .move(edge: .top).combined(with: .opacity)
        case "slide-left":
            return .move(edge: .trailing).combined(with: .opacity)
        case "slide-right":
            return .move(edge: .leading).combined(with: .opacity)
        default:
            return nil
        }
    }

    public static func resolvedIfTransitionDurationSec(_ prop: ResolvedPropValue?) -> Double {
        if case .number(let ms) = prop, ms.isFinite, ms > 0 {
            return ms / 1000.0
        }
        return 0.25
    }

    static func collectIfTransitionEntries(
        children: [RenderNode],
        effectiveProps: (RenderNode) -> [String: ResolvedPropValue]
    ) -> [RefinelIfTransitionEntry] {
        var entries: [RefinelIfTransitionEntry] = []
        for child in children where child.kind == "if" {
            let p = effectiveProps(child)
            guard resolveIfTransition(p["transition"]) != nil else { continue }
            let durationSec = resolvedIfTransitionDurationSec(p["duration"])
            let active = child.activeBranch ?? !child.children.isEmpty
            entries.append(RefinelIfTransitionEntry(id: child.id, active: active, durationSec: durationSec))
        }
        return entries
    }

    /// M5 deterministic unmatched-state fallback rule for `tabs`.
    public static func resolveActiveTabIndex(
        tabs: [RenderNode],
        boundValue: String,
        effectiveProps: (RenderNode) -> [String: ResolvedPropValue] = { node in
            Dictionary(uniqueKeysWithValues: node.props.map { ($0.name, $0.value) })
        }
    ) -> Int {
        guard !tabs.isEmpty else { return 0 }
        for (idx, tab) in tabs.enumerated() {
            let p = effectiveProps(tab)
            if case .string(let val) = p["value"], val == boundValue {
                return idx
            }
        }
        for (idx, tab) in tabs.enumerated() {
            let p = effectiveProps(tab)
            if case .bool(true) = p["disabled"] {
                continue
            }
            return idx
        }
        return 0
    }

    /// Safe `TabView` / `Picker` selection value applying M5 unmatched fallback.
    public static func resolveSafeTabBindingValue(
        tabs: [RenderNode],
        boundValue: String,
        effectiveProps: (RenderNode) -> [String: ResolvedPropValue] = { node in
            Dictionary(uniqueKeysWithValues: node.props.map { ($0.name, $0.value) })
        }
    ) -> String {
        guard !tabs.isEmpty else { return boundValue }
        let idx = resolveActiveTabIndex(tabs: tabs, boundValue: boundValue, effectiveProps: effectiveProps)
        let p = effectiveProps(tabs[idx])
        if case .string(let val) = p["value"] {
            return val
        }
        return boundValue
    }

    /// Direct `option` child nodes inside `segmented`, `radio-group`, or `select`.
    public static func resolveOptionNodes(_ node: RenderNode) -> [RenderNode] {
        node.children.filter { $0.kind == "option" }
    }

    /// Split `disclosure` children into optional `disclosure-header` and layout body children.
    public static func splitDisclosureChildren(_ children: [RenderNode]) -> (header: RenderNode?, body: [RenderNode]) {
        let filtered = filterLayoutChildren(children)
        var header: RenderNode?
        var body: [RenderNode] = []
        for child in filtered {
            if child.kind == "disclosure-header" {
                if header == nil {
                    header = child
                }
            } else {
                body.append(child)
            }
        }
        return (header, body)
    }

    /// Returns true if any `option` node carries primitive child views.
    public static func hasRichOptions(
        _ options: [RenderNode],
        effectiveProps: (RenderNode) -> [String: ResolvedPropValue] = { node in
            Dictionary(uniqueKeysWithValues: node.props.map { ($0.name, $0.value) })
        }
    ) -> Bool {
        _ = effectiveProps
        return options.contains { !filterLayoutChildren($0.children).isEmpty }
    }

    /// Returns true when `segmented` must use its hybrid `HStack` renderer:
    /// when any `option` has primitive children OR carries both non-empty `:label` and `:icon`.
    public static func segmentedNeedsHybrid(
        _ options: [RenderNode],
        effectiveProps: (RenderNode) -> [String: ResolvedPropValue] = { node in
            Dictionary(uniqueKeysWithValues: node.props.map { ($0.name, $0.value) })
        }
    ) -> Bool {
        for opt in options {
            if !filterLayoutChildren(opt.children).isEmpty {
                return true
            }
            let p = effectiveProps(opt)
            let hasLabel: Bool = {
                if case .string(let s) = p["label"], !s.isEmpty { return true }
                return false
            }()
            let hasIcon: Bool = {
                switch p["icon"] {
                case .icon(let name, _): return !name.isEmpty
                case .keyword(let k): return !k.isEmpty
                case .string(let s): return !s.isEmpty
                default: return false
                }
            }()
            if hasLabel && hasIcon {
                return true
            }
        }
        return false
    }

    struct CircularArcSegment: Equatable {
        let startDegrees: Double
        let endDegrees: Double
        let width: CGFloat
    }

    static func isCircularCornerRadii(corners: RefinelCornerRadii, size: CGSize) -> Bool {
        let halfMin = min(size.width, size.height) / 2.0
        guard halfMin > 0 else { return false }
        let minRadius = min(
            min(corners.topLeading, corners.topTrailing),
            min(corners.bottomTrailing, corners.bottomLeading)
        )
        return minRadius >= halfMin - 0.5
    }

    /// Merge adjacent positive circular border quadrants with matching stroke width into seamless arcs.
    static func circularArcSegments(borders: RefinelEdgeBorders) -> [CircularArcSegment] {
        // Order clockwise around the circle starting at top: top (-135..-45), right (-45..45), bottom (45..135), left (135..225).
        let quadrants: [(start: Double, end: Double, width: CGFloat)] = [
            (-135, -45, borders.top),
            (-45, 45, borders.right),
            (45, 135, borders.bottom),
            (135, 225, borders.left)
        ]
        var segments: [CircularArcSegment] = []
        for q in quadrants where q.width > 0 {
            if let last = segments.last,
               abs(last.endDegrees - q.start) < 0.001,
               abs(last.width - q.width) < 0.001 {
                segments[segments.count - 1] = CircularArcSegment(
                    startDegrees: last.startDegrees,
                    endDegrees: q.end,
                    width: last.width
                )
            } else {
                segments.append(CircularArcSegment(startDegrees: q.start, endDegrees: q.end, width: q.width))
            }
        }
        // Merge wrap-around left->top segment when widths match.
        if segments.count >= 2,
           let first = segments.first,
           let last = segments.last,
           abs(last.endDegrees - 225) < 0.001,
           abs(first.startDegrees - (-135)) < 0.001,
           abs(last.width - first.width) < 0.001 {
            segments[0] = CircularArcSegment(
                startDegrees: last.startDegrees,
                endDegrees: first.endDegrees + 360,
                width: first.width
            )
            segments.removeLast()
        }
        return segments
    }

    static func numberValue(_ value: ResolvedPropValue?) -> CGFloat? {
        guard case .number(let n) = value, n.isFinite else { return nil }
        return CGFloat(n)
    }

    static func positiveNumberValue(_ value: ResolvedPropValue?) -> CGFloat? {
        guard let n = numberValue(value), n > 0 else { return nil }
        return n
    }

    static func percentValue(_ value: ResolvedPropValue?) -> Double? {
        guard case .percent(let n) = value, n.isFinite else { return nil }
        return n
    }

    static func keywordValue(_ value: ResolvedPropValue?) -> String? {
        switch value {
        case .keyword(let k):
            return k.hasPrefix(":") ? String(k.dropFirst()) : k
        case .string(let s):
            return s.hasPrefix(":") ? String(s.dropFirst()) : s
        default:
            return nil
        }
    }

    static func colorValue(_ value: ResolvedPropValue?, colorScheme: ColorScheme) -> Color? {
        switch value {
        case .color(let light, let dark):
            return Color(refinelHex: colorScheme == .dark ? dark : light)
        case .string(let hex):
            return Color(refinelHex: hex)
        default:
            return nil
        }
    }

    static func horizontalAlignment(from keyword: String?) -> HorizontalAlignment {
        switch keyword?.lowercased() {
        case "center", "top", "bottom": return .center
        case "trailing", "right", "top-trailing", "right-top", "bottom-trailing", "right-bottom":
            return .trailing
        default: return .leading
        }
    }

    static func resolvedCornerRadii(_ props: [String: ResolvedPropValue], defaultRadius: CGFloat) -> RefinelCornerRadii {
        let base = numberValue(props["radius"]) ?? defaultRadius
        let top = numberValue(props["radius-top"]) ?? base
        let bottom = numberValue(props["radius-bottom"]) ?? base
        return RefinelCornerRadii(
            topLeading: numberValue(props["radius-top-left"]) ?? top,
            topTrailing: numberValue(props["radius-top-right"]) ?? top,
            bottomTrailing: numberValue(props["radius-bottom-right"]) ?? bottom,
            bottomLeading: numberValue(props["radius-bottom-left"]) ?? bottom
        )
    }

    static func resolvedEdgeBorders(_ props: [String: ResolvedPropValue]) -> RefinelEdgeBorders {
        let base = numberValue(props["border"]) ?? 0
        return RefinelEdgeBorders(
            top: numberValue(props["border-top"]) ?? base,
            right: numberValue(props["border-right"]) ?? base,
            bottom: numberValue(props["border-bottom"]) ?? base,
            left: numberValue(props["border-left"]) ?? base
        )
    }

    public static func shouldUseLazyStack(
        stackKind: String,
        scrollAxes: Axis.Set?,
        wraps: Bool,
        ancestorScrollV: Bool,
        ancestorScrollH: Bool,
        children: [RenderNode],
        hasTransitionedIf: Bool = false
    ) -> Bool {
        guard !wraps, !hasTransitionedIf, let scrollAxes else { return false }
        guard children.contains(where: { $0.kind == "for" }) else { return false }
        if children.contains(where: { child in
            child.kind == "if" && resolveIfTransition(child.prop(named: "transition")?.value) != nil
        }) {
            return false
        }
        switch stackKind {
        case "vstack":
            return scrollAxes == .vertical && !ancestorScrollV
        case "hstack":
            return scrollAxes == .horizontal && !ancestorScrollH
        default:
            return false
        }
    }

    public static func resolvedPaddingEdges(
        _ props: [String: ResolvedPropValue],
        defaultH: CGFloat = 0,
        defaultV: CGFloat = 0
    ) -> RefinelSpacingInsets {
        func num(_ key: String) -> CGFloat? {
            if case .number(let n) = props[key] { return CGFloat(n) }
            return nil
        }
        let base = num("padding")
        let axisX = num("padding-x") ?? base ?? defaultH
        let axisY = num("padding-y") ?? base ?? defaultV
        return RefinelSpacingInsets(
            top: num("padding-top") ?? axisY,
            right: num("padding-right") ?? axisX,
            bottom: num("padding-bottom") ?? axisY,
            left: num("padding-left") ?? axisX
        )
    }

    public static func resolvedMarginEdges(_ props: [String: ResolvedPropValue]) -> RefinelSpacingInsets {
        func num(_ key: String) -> CGFloat? {
            if case .number(let n) = props[key] { return CGFloat(n) }
            return nil
        }
        let base = num("margin") ?? 0
        let axisX = num("margin-x") ?? base
        let axisY = num("margin-y") ?? base
        return RefinelSpacingInsets(
            top: num("margin-top") ?? axisY,
            right: num("margin-right") ?? axisX,
            bottom: num("margin-bottom") ?? axisY,
            left: num("margin-left") ?? axisX
        )
    }

    public static func resolveSubmitLabel(_ prop: ResolvedPropValue?) -> SubmitLabel {
        let raw: String?
        switch prop {
        case .keyword(let k): raw = k
        case .string(let s): raw = s
        default: raw = nil
        }
        switch RefinelTypography.normalizeKeyword(raw)?.lowercased() {
        case "done": return .done
        case "go": return .go
        case "next": return .next
        case "search": return .search
        case "send": return .send
        default: return .return
        }
    }

    public static func formatStepperValue(_ value: Double, isInt: Bool) -> String {
        if isInt || value.truncatingRemainder(dividingBy: 1.0) == 0 {
            return String(Int64(value.rounded()))
        }
        var formatted = String(format: "%.2f", locale: Locale(identifier: "en_US_POSIX"), value)
        while formatted.hasSuffix("0") { formatted.removeLast() }
        if formatted.hasSuffix(".") { formatted.removeLast() }
        return formatted
    }

    public static func parseISODate(_ raw: String?) -> Date? {
        guard let raw, !raw.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return nil }
        let fmt = DateFormatter()
        fmt.locale = Locale(identifier: "en_US_POSIX")
        fmt.timeZone = TimeZone(secondsFromGMT: 0)
        fmt.dateFormat = "yyyy-MM-dd"
        return fmt.date(from: raw.trimmingCharacters(in: .whitespacesAndNewlines))
    }

    public static func formatISODate(_ date: Date) -> String {
        let fmt = DateFormatter()
        fmt.locale = Locale(identifier: "en_US_POSIX")
        fmt.timeZone = TimeZone(secondsFromGMT: 0)
        fmt.dateFormat = "yyyy-MM-dd"
        return fmt.string(from: date)
    }
}
