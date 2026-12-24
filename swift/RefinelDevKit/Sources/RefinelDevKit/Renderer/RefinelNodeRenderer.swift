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

    @Environment(\.colorScheme) private var environmentColorScheme

    public init(
        node: RenderNode,
        client: RefinelDevClient,
        isRoot: Bool = false,
        applyPreviewOverrides: Bool = true,
        onInvokeAction: ((String, [RuntimeValue]) -> Void)? = nil,
        onSetState: ((String, RuntimeValue) -> Void)? = nil
    ) {
        self.node = node
        self.client = client
        self.isRoot = isRoot
        self.applyPreviewOverrides = applyPreviewOverrides
        self.onInvokeAction = onInvokeAction
        self.onSetState = onSetState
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
            ForEach(node.children) { child in
                childRenderer(for: child, isRoot: false)
            }
        } else if case .bool(false) = resolvedProps["visible"] {
            EmptyView()
        } else {
            AnyView(
                renderedBody(props: resolvedProps)
                    .modifier(RefinelVisualEffectsModifier(props: resolvedProps))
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
            )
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
            let alignment = horizontalAlignment(from: keywordValue(props["align"]))
            let spacing = numberValue(props["gap"]) ?? 0
            let justify = keywordValue(props["justify"])?.lowercased()
            let scrollAxis = scrollAxes(from: props["scroll"])
            containerStyled(
                wrapInScrollViewIfNeeded(
                    VStack(alignment: alignment, spacing: spacing) {
                        stackChildren(justify: justify)
                    },
                    axes: scrollAxis
                ),
                props: props,
                alignment: boxAlignment(from: keywordValue(props["align"]))
            )

        case "hstack":
            let alignKeyword = keywordValue(props["align"])
            let alignment = alignKeyword == nil ? VerticalAlignment.center : verticalAlignment(from: alignKeyword)
            let spacing = numberValue(props["gap"]) ?? 0
            let justify = keywordValue(props["justify"])?.lowercased()
            let scrollAxis = scrollAxes(from: props["scroll"])
            let wraps = containerWrapEnabled(props["wrap"])
            let boxAlign = alignKeyword == nil ? Alignment.leading : boxAlignment(from: alignKeyword)
            containerStyled(
                wrapInScrollViewIfNeeded(
                    Group {
                        if wraps {
                            RefinelDevFlowLayout(spacing: spacing) {
                                ForEach(node.children) { child in
                                    childRenderer(for: child, isRoot: false)
                                }
                            }
                        } else {
                            HStack(alignment: alignment, spacing: spacing) {
                                stackChildren(justify: justify)
                            }
                        }
                    },
                    axes: scrollAxis
                ),
                props: props,
                alignment: boxAlign
            )

        case "box", "zstack":
            let alignment = boxAlignment(from: keywordValue(props["align"]))
            let scrollAxis = scrollAxes(from: props["scroll"])
            containerStyled(
                wrapInScrollViewIfNeeded(
                    ZStack(alignment: alignment) {
                        ForEach(node.children) { child in
                            childRenderer(for: child, isRoot: false)
                        }
                    },
                    axes: scrollAxis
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
            let gridColumns = Array(
                repeating: GridItem(.flexible(), spacing: colGap, alignment: alignment),
                count: cols
            )
            let flatChildren = flattenedGridChildren(node.children)
            containerStyled(
                wrapInScrollViewIfNeeded(
                    LazyVGrid(columns: gridColumns, alignment: hAlign, spacing: rowGap) {
                        ForEach(flatChildren) { child in
                            childRenderer(for: child, isRoot: false)
                                .frame(maxWidth: .infinity, alignment: alignment)
                        }
                    },
                    axes: scrollAxis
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
            let textValue = stringValue(props["value"]) ?? ""
            let iconName = iconValue(props["icon"])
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
                    if let iconName {
                        HStack(spacing: 6) {
                            Image(systemName: RefinelIcons.sfSymbolName(for: iconName))
                                .font(font)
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
                } else if let iconName {
                    if textValue.isEmpty {
                        Image(systemName: RefinelIcons.sfSymbolName(for: iconName))
                            .font(font)
                            .foregroundStyle(fgColor ?? Color.primary)
                    } else {
                        HStack(spacing: 6) {
                            Image(systemName: RefinelIcons.sfSymbolName(for: iconName))
                                .font(font)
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
                props: props
            )
            .id(node.id)

        case "span":
            EmptyView()

        case "button":
            let sourceID = node.sourceId ?? node.id
            let labelText = stringValue(props["label"]) ?? ""
            let iconName = iconValue(props["icon"])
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
                            ForEach(node.children) { child in
                                childRenderer(for: child, isRoot: false)
                            }
                        },
                        props: props,
                        alignment: .center
                    )
                } else {
                    buttonLabelView(
                        labelText: labelText,
                        iconName: iconName,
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
            .id(node.id)

        case "if":
            Group {
                if let activeChild = node.children.first {
                    childRenderer(for: activeChild, isRoot: isRoot)
                }
            }
            .id(node.id)

        case "for":
            ForEach(node.children) { child in
                childRenderer(for: child, isRoot: false)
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
            let paddingVal = numberValue(props["padding"])
            let marginVal = numberValue(props["margin"])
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

            RefinelTextFieldView(
                placeholder: placeholder,
                stateName: bound?.stateName,
                externalValue: bound?.value ?? "",
                font: font,
                fgColor: fgColor,
                align: alignKeyword.map { textAlignment(from: $0) },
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
                isRoot: isRoot,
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
            let explicitW = numberValue(props["width"])
            let explicitH = numberValue(props["height"])
            let widthPercentVal = isRoot ? nil : percentValue(props["width"])
            let heightPercentVal = isRoot ? nil : percentValue(props["height"])
            let widthFill = !isRoot && isFillValue(props["width"])
            let heightFill = !isRoot && isFillValue(props["height"])
            let aspectRatioVal = positiveNumberValue(props["aspect-ratio"])
            let hasW = explicitW != nil || widthPercentVal != nil || widthFill
            let hasH = explicitH != nil || heightPercentVal != nil || heightFill
            let widthVal: CGFloat? = (isRoot || hasW || (aspectRatioVal != nil && hasH)) ? explicitW : 200
            let heightVal: CGFloat? = (isRoot || hasH || aspectRatioVal != nil) ? explicitH : 140
            let radiusVal = numberValue(props["radius"]) ?? 0
            let fitKw = keywordValue(props["fit"]) ?? "cover"
            let bgColor = colorValue(props["bg"])
            let borderVal = numberValue(props["border"]) ?? 0
            let borderColor = colorValue(props["border-color"]) ?? Color.primary
            let shadowVal = numberValue(props["shadow"])
            let marginX = numberValue(props["margin-x"]) ?? numberValue(props["margin"]) ?? 0
            let marginY = numberValue(props["margin-y"]) ?? numberValue(props["margin"]) ?? 0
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
            .clipShape(RoundedRectangle(cornerRadius: radiusVal, style: .continuous))
            .refinelElementShadow(shadowVal)
            let borderedImage = Group {
                if borderVal > 0 {
                    framedImage.overlay(
                        RoundedRectangle(cornerRadius: radiusVal, style: .continuous)
                            .strokeBorder(borderColor, lineWidth: borderVal)
                    )
                } else {
                    framedImage
                }
            }
            borderedImage
                .padding(.horizontal, marginX)
                .padding(.vertical, marginY)
                .id(node.id)

        case "toggle":
            let label = stringValue(props["label"]) ?? ""
            let bound = stateBindValue(props["bind"])
            let checked = bound?.value == "true"
            let accent = colorValue(props["accent"]) ?? .accentColor
            let changeAction = actionValue(props["on-change"])
            Toggle(label, isOn: Binding(
                get: { checked },
                set: { next in
                    if let name = bound?.stateName {
                        triggerSetState(name: name, value: .bool(next))
                    }
                    if let action = changeAction {
                        triggerAction(action.name, args: action.args)
                    }
                }
            ))
            .tint(accent)
            .id(node.id)

        case "checkbox":
            let label = stringValue(props["label"]) ?? ""
            let bound = stateBindValue(props["bind"])
            let checked = bound?.value == "true"
            let accent = colorValue(props["accent"]) ?? .accentColor
            let fg = colorValue(props["color"]) ?? .primary
            let changeAction = actionValue(props["on-change"])
            Button {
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
                    if !label.isEmpty {
                        Text(label).foregroundStyle(fg)
                    }
                }
            }
            .buttonStyle(.plain)
            .id(node.id)

        case "slider":
            let bound = stateBindValue(props["bind"])
            let minVal = Double(numberValue(props["min"]) ?? 0)
            let maxVal = Double(numberValue(props["max"]) ?? 100)
            let curVal = Double(bound?.value ?? "") ?? minVal
            let accent = colorValue(props["accent"]) ?? .accentColor
            let changeAction = actionValue(props["on-change"])
            let isInt: Bool = {
                guard let name = bound?.stateName,
                      case .int = client.snapshot?.state[name] else { return false }
                return true
            }()
            Slider(
                value: Binding(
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
                ),
                in: minVal...max(minVal + 0.001, maxVal)
            )
            .tint(accent)
            .id(node.id)

        case "select":
            let bound = stateBindValue(props["bind"])
            let options: [String] = {
                if case .stringList(let list) = props["options"] { return list }
                return []
            }()
            let changeAction = actionValue(props["on-change"])
            Picker("", selection: Binding(
                get: { bound?.value ?? "" },
                set: { next in
                    if let name = bound?.stateName {
                        triggerSetState(name: name, value: .string(next))
                    }
                    if let action = changeAction {
                        triggerAction(action.name, args: action.args)
                    }
                }
            )) {
                ForEach(options, id: \.self) { opt in
                    Text(opt).tag(opt)
                }
            }
            .pickerStyle(.menu)
            .id(node.id)

        case "date-picker":
            let bound = stateBindValue(props["bind"])
            let changeAction = actionValue(props["on-change"])
            DatePicker(
                "",
                selection: Binding(
                    get: {
                        let fmt = DateFormatter()
                        fmt.dateFormat = "yyyy-MM-dd"
                        return fmt.date(from: bound?.value ?? "") ?? Date()
                    },
                    set: { next in
                        let fmt = DateFormatter()
                        fmt.dateFormat = "yyyy-MM-dd"
                        if let name = bound?.stateName {
                            triggerSetState(name: name, value: .string(fmt.string(from: next)))
                        }
                        if let action = changeAction {
                            triggerAction(action.name, args: action.args)
                        }
                    }
                ),
                displayedComponents: .date
            )
            .labelsHidden()
            .id(node.id)

        case "text-area":
            let bound = stateBindValue(props["bind"])
            let placeholder = stringValue(props["placeholder"]) ?? ""
            let rows = Double(numberValue(props["rows"]) ?? 4)
            let bg = colorValue(props["bg"]) ?? Color.secondary.opacity(0.08)
            let radiusVal = numberValue(props["radius"]) ?? 8
            let changeAction = actionValue(props["on-change"])
            ZStack(alignment: .topLeading) {
                TextEditor(text: Binding(
                    get: { bound?.value ?? "" },
                    set: { next in
                        if let name = bound?.stateName {
                            triggerSetState(name: name, value: .string(next))
                        }
                        if let action = changeAction {
                            triggerAction(action.name, args: action.args)
                        }
                    }
                ))
                .scrollContentBackground(.hidden)
                .frame(minHeight: max(60, rows * 22))
                if (bound?.value ?? "").isEmpty && !placeholder.isEmpty {
                    Text(placeholder)
                        .foregroundStyle(.secondary.opacity(0.6))
                        .padding(.top, 8)
                        .padding(.leading, 5)
                        .allowsHitTesting(false)
                }
            }
            .padding(8)
            .background(bg)
            .clipShape(RoundedRectangle(cornerRadius: radiusVal, style: .continuous))
            .id(node.id)

        case "password-field":
            let bound = stateBindValue(props["bind"])
            let placeholder = stringValue(props["placeholder"]) ?? ""
            let bg = colorValue(props["bg"]) ?? Color.secondary.opacity(0.08)
            let radiusVal = numberValue(props["radius"]) ?? 8
            let submitAction = actionValue(props["on-submit"])
            let changeAction = actionValue(props["on-change"])
            SecureField(placeholder, text: Binding(
                get: { bound?.value ?? "" },
                set: { next in
                    if let name = bound?.stateName {
                        triggerSetState(name: name, value: .string(next))
                    }
                    if let action = changeAction {
                        triggerAction(action.name, args: action.args)
                    }
                }
            ))
            .textFieldStyle(.plain)
            .padding(.horizontal, 12)
            .padding(.vertical, 10)
            .background(bg)
            .clipShape(RoundedRectangle(cornerRadius: radiusVal, style: .continuous))
            .onSubmit {
                if let action = submitAction {
                    triggerAction(action.name, args: action.args)
                }
            }
            .id(node.id)

        case "spinner":
            let size = numberValue(props["size"]) ?? 24
            let tint = colorValue(props["color"]) ?? .accentColor
            ProgressView()
                .progressViewStyle(.circular)
                .tint(tint)
                .frame(width: size, height: size)
                .id(node.id)

        case "divider":
            let vertical = keywordValue(props["orientation"]) == "vertical"
            let thickness = numberValue(props["thickness"]) ?? 1
            let color = colorValue(props["color"]) ?? Color.secondary.opacity(0.25)
            Rectangle()
                .fill(color)
                .frame(
                    width: vertical ? thickness : nil,
                    height: vertical ? nil : thickness
                )
                .id(node.id)

        default:
            Text(node.kind)
                .font(.caption.monospaced())
                .foregroundStyle(.secondary)
                .id(node.id)
        }
    }

    private func childRenderer(for child: RenderNode, isRoot: Bool) -> AnyView {
        AnyView(
            RefinelNodeRenderer(
                node: child,
                client: client,
                isRoot: isRoot,
                applyPreviewOverrides: applyPreviewOverrides,
                onInvokeAction: onInvokeAction,
                onSetState: onSetState
            )
        )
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

    @ViewBuilder
    private func stackChildren(justify: String?) -> some View {
        let outerSpacers = justify == "space-around" || justify == "around" || justify == "space-evenly" || justify == "evenly"
        let innerSpacers = outerSpacers || justify == "space-between" || justify == "between"
        if outerSpacers {
            Spacer(minLength: 0)
        }
        ForEach(Array(node.children.enumerated()), id: \.element.id) { index, child in
            if innerSpacers && index > 0 {
                Spacer(minLength: 0)
            }
            childRenderer(for: child, isRoot: false)
        }
        if outerSpacers {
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
        axes: Axis.Set?
    ) -> some View {
        if let axes {
            ScrollView(axes) {
                content
            }
        } else {
            content
        }
    }

    private func flattenedGridChildren(_ children: [RenderNode]) -> [RenderNode] {
        var result: [RenderNode] = []
        for child in children {
            if child.kind == "if" || child.kind == "for" {
                result.append(contentsOf: flattenedGridChildren(child.children))
            } else {
                result.append(child)
            }
        }
        return result
    }

    @ViewBuilder
    private func containerStyled<Content: View>(
        _ content: Content,
        props: [String: ResolvedPropValue],
        alignment: Alignment,
        defaultFillWidth: Bool = false
    ) -> some View {
        let basePadding = numberValue(props["padding"]) ?? 0
        let padX = numberValue(props["padding-x"]) ?? basePadding
        let padY = numberValue(props["padding-y"]) ?? basePadding
        let baseMargin = numberValue(props["margin"]) ?? 0
        let marginX = numberValue(props["margin-x"]) ?? baseMargin
        let marginY = numberValue(props["margin-y"]) ?? baseMargin
        let widthVal = numberValue(props["width"])
        let heightVal = numberValue(props["height"])
        let widthPercentVal = isRoot ? nil : percentValue(props["width"])
        let heightPercentVal = isRoot ? nil : percentValue(props["height"])
        let widthFill = !isRoot && (isFillValue(props["width"]) || (defaultFillWidth && widthVal == nil && widthPercentVal == nil))
        let heightFill = !isRoot && isFillValue(props["height"])
        let bgStyle = backgroundShapeStyle(props["bg"])
        let backdropBlur = numberValue(props["backdrop-blur"]) ?? 0
        let cornerRadii = resolvedCornerRadii(props, defaultRadius: 0)
        let hasCorners = cornerRadii.anyPositive
        let edgeBorders = resolvedEdgeBorders(props)
        let borderColor = colorValue(props["border-color"]) ?? Color.primary
        let shadowVal = numberValue(props["shadow"])
        let tapAction = actionValue(props["on-tap"])
        let sourceID = node.sourceId ?? node.id
        let hasTapTrigger = client.hasAnimationTrigger(event: "tap", sourceId: sourceID)

        let padded = provideParentSizeIfNeeded(content, alignment: alignment)
            .padding(.horizontal, padX)
            .padding(.vertical, padY)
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
        let frosted = percentFramed.modifier(RefinelBackdropBlurModifier(radius: backdropBlur))
        let backgrounded = frosted.background(bgStyle)
        let decorated = Group {
            if hasCorners {
                backgrounded.clipShape(cornerRadii.shape)
            } else {
                backgrounded
            }
        }
        let shadowed = Group {
            if let shadowVal, shadowVal > 0 {
                decorated
                    .shadow(
                        color: Color.black.opacity(Double(min(max(shadowVal / 100, 0), 1))),
                        radius: 12,
                        x: 0,
                        y: 4
                    )
            } else {
                decorated
            }
        }
        let bordered = shadowed.modifier(
            RefinelEdgeBorderModifier(
                borders: edgeBorders,
                color: borderColor,
                corners: cornerRadii
            )
        )
        let tappable = Group {
            if tapAction != nil || hasTapTrigger {
                bordered
                    .contentShape(Rectangle())
                    .onTapGesture {
                        if let tapAction {
                            triggerAction(tapAction.name, args: tapAction.args)
                        }
                        if hasTapTrigger {
                            triggerAnimationEvent(event: "tap", sourceId: sourceID)
                        }
                    }
            } else {
                bordered
            }
        }
        let spaced = tappable
            .padding(.horizontal, marginX)
            .padding(.vertical, marginY)

        spaced
            .id(node.id)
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

    @ViewBuilder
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
        props: [String: ResolvedPropValue] = [:]
    ) -> some View {
        let backdropBlur = numberValue(props["backdrop-blur"]) ?? 0
        let bgStyle = backgroundShapeStyle(props["bg"])
        let corners = resolvedCornerRadii(props, defaultRadius: 0)
        let borders = resolvedEdgeBorders(props)
        let borderColor = colorValue(props["border-color"]) ?? Color.primary

        let step1 = Group {
            if let padding {
                content.padding(padding)
            } else {
                content
            }
        }
        let step2Fixed = Group {
            if isRoot {
                step1.frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if width != nil || height != nil {
                step1.frame(width: width, height: height)
            } else {
                step1
            }
        }
        let step2 = step2Fixed
            .refinelPercentSize(
                widthPercent: widthPercent,
                heightPercent: heightPercent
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
                widthFill: !isRoot && isFillValue(props["width"]),
                heightFill: !isRoot && isFillValue(props["height"]),
                aspectRatio: isRoot ? nil : positiveNumberValue(props["aspect-ratio"])
            )
        let step3 = step2
            .modifier(RefinelBackdropBlurModifier(radius: backdropBlur))
            .background(bgStyle)
        let clipped = Group {
            if corners.anyPositive {
                step3.clipShape(corners.shape)
            } else {
                step3
            }
        }
        let shadowed = clipped.refinelElementShadow(shadow)
        let bordered = shadowed.modifier(
            RefinelEdgeBorderModifier(
                borders: borders,
                color: borderColor,
                corners: corners
            )
        )
        if let margin, margin > 0 {
            bordered.padding(margin)
        } else {
            bordered
        }
    }

    @ViewBuilder
    private func buttonLabelView(
        labelText: String,
        iconName: String?,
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
        let base = Group {
            if let iconName {
                if labelText.isEmpty {
                    Image(systemName: RefinelIcons.sfSymbolName(for: iconName))
                        .font(font)
                        .foregroundStyle(fgColor ?? Color.primary)
                } else {
                    HStack(spacing: 6) {
                        Image(systemName: RefinelIcons.sfSymbolName(for: iconName))
                            .font(font)
                        Text(labelText)
                            .font(font)
                    }
                    .foregroundStyle(fgColor ?? Color.primary)
                }
            } else {
                Text(labelText)
                    .font(font)
                    .foregroundStyle(fgColor ?? Color.primary)
            }
        }

        let isIconOnly = iconName != nil && labelText.isEmpty
        let hasExplicitSize = !isRoot && (width != nil || height != nil)
        let padded = Group {
            if let padding {
                base.padding(padding)
            } else if isIconOnly && hasExplicitSize {
                base
            } else if isIconOnly {
                base.padding(10)
            } else {
                base.padding(EdgeInsets(top: 10, leading: 16, bottom: 10, trailing: 16))
            }
        }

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
                minWidth: isRoot ? nil : numberValue(props["min-width"]),
                maxWidth: isRoot ? nil : numberValue(props["max-width"]),
                minHeight: isRoot ? nil : numberValue(props["min-height"]),
                maxHeight: isRoot ? nil : numberValue(props["max-height"]),
                minWidthPercent: isRoot ? nil : percentValue(props["min-width"]),
                maxWidthPercent: isRoot ? nil : percentValue(props["max-width"]),
                minHeightPercent: isRoot ? nil : percentValue(props["min-height"]),
                maxHeightPercent: isRoot ? nil : percentValue(props["max-height"]),
                widthFill: !isRoot && isFillValue(props["width"]),
                heightFill: !isRoot && isFillValue(props["height"]),
                aspectRatio: isRoot ? nil : positiveNumberValue(props["aspect-ratio"])
            )

        let styled = framed
            .modifier(RefinelBackdropBlurModifier(radius: numberValue(resolvedProps["backdrop-blur"]) ?? 0))
            .background(backgroundShapeStyle(resolvedProps["bg"]))
            .clipShape(resolvedCornerRadii(resolvedProps, defaultRadius: radius).shape)
            .refinelElementShadow(shadow)
        let bordered = styled.modifier(
            RefinelEdgeBorderModifier(
                borders: resolvedEdgeBorders(resolvedProps),
                color: borderColor ?? Color.primary,
                corners: resolvedCornerRadii(resolvedProps, defaultRadius: radius)
            )
        )
        bordered
            .padding(margin ?? 0)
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
                let val = stringValue(sprops["value"]) ?? ""
                var seg = AttributedString(val)
                let segSize = numberValue(sprops["size"]) ?? parentSize
                let segFont = RefinelTypography.resolveFont(
                    fontProp: sprops["font"] ?? parentProps["font"],
                    size: segSize,
                    weightKeyword: keywordValue(sprops["weight"]) ?? keywordValue(parentProps["weight"]),
                    defaultWeight: "regular"
                )
                seg.font = segFont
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
        case .icon(let name): return name
        case .asset(_, let path): return path
        case .stringList(let values): return values.joined(separator: ", ")
        case .percent, .color, .linearGradient, .action: return nil
        }
    }

    private func iconValue(_ value: ResolvedPropValue?) -> String? {
        switch value {
        case .icon(let name):
            return RefinelIcons.normalize(name)
        case .keyword(let kw):
            let trimmed = kw.trimmingCharacters(in: .whitespacesAndNewlines)
            if trimmed.hasPrefix(":icon/") || trimmed.hasPrefix("icon/") {
                return RefinelIcons.normalize(trimmed)
            }
            return nil
        default:
            return nil
        }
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
    let padding: CGFloat?
    let margin: CGFloat?
    let width: CGFloat?
    let height: CGFloat?
    let widthPercent: Double?
    let heightPercent: Double?
    let bgColor: Color?
    let radius: CGFloat?
    let borderWidth: CGFloat?
    let borderColor: Color?
    let shadow: CGFloat?
    let isRoot: Bool
    let onSetState: (String, RuntimeValue) -> Void
    let onSubmit: (() -> Void)?

    @State private var localText: String
    @State private var pendingEchoValues: [String] = []

    init(
        placeholder: String,
        stateName: String?,
        externalValue: String,
        font: Font,
        fgColor: Color?,
        align: TextAlignment?,
        padding: CGFloat?,
        margin: CGFloat?,
        width: CGFloat?,
        height: CGFloat?,
        widthPercent: Double?,
        heightPercent: Double?,
        bgColor: Color?,
        radius: CGFloat?,
        borderWidth: CGFloat?,
        borderColor: Color?,
        shadow: CGFloat?,
        isRoot: Bool,
        onSetState: @escaping (String, RuntimeValue) -> Void,
        onSubmit: (() -> Void)?
    ) {
        self.placeholder = placeholder
        self.stateName = stateName
        self.externalValue = externalValue
        self.font = font
        self.fgColor = fgColor
        self.align = align
        self.padding = padding
        self.margin = margin
        self.width = width
        self.height = height
        self.widthPercent = widthPercent
        self.heightPercent = heightPercent
        self.bgColor = bgColor
        self.radius = radius
        self.borderWidth = borderWidth
        self.borderColor = borderColor
        self.shadow = shadow
        self.isRoot = isRoot
        self.onSetState = onSetState
        self.onSubmit = onSubmit
        _localText = State(initialValue: externalValue)
    }

    var body: some View {
        let binding = Binding<String>(
            get: { localText },
            set: { newValue in
                guard newValue != localText else { return }
                localText = newValue
                if let stateName {
                    pendingEchoValues.append(newValue)
                    if pendingEchoValues.count > 32 {
                        pendingEchoValues.removeFirst(pendingEchoValues.count - 32)
                    }
                    onSetState(stateName, .string(newValue))
                }
            }
        )

        let effectiveField = Group {
            if let align {
                TextField(placeholder, text: binding)
                    .textFieldStyle(.plain)
                    .font(font)
                    .foregroundStyle(fgColor ?? Color.primary)
                    .multilineTextAlignment(align)
            } else {
                TextField(placeholder, text: binding)
                    .textFieldStyle(.plain)
                    .font(font)
                    .foregroundStyle(fgColor ?? Color.primary)
            }
        }
        .onSubmit {
            onSubmit?()
        }

        let padded = Group {
            if let padding {
                effectiveField.padding(padding)
            } else {
                effectiveField.padding(EdgeInsets(top: 10, leading: 12, bottom: 10, trailing: 12))
            }
        }

        let framedFixed = Group {
            if isRoot {
                padded.frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if width != nil || height != nil {
                padded.frame(width: width, height: height)
            } else {
                padded
            }
        }
        let framed = framedFixed.refinelPercentSize(
            widthPercent: widthPercent,
            heightPercent: heightPercent
        )

        let backgrounded = framed.background(bgColor ?? Color.clear)
        let clipped = Group {
            if let radius, radius > 0 {
                backgrounded.clipShape(RoundedRectangle(cornerRadius: radius, style: .continuous))
            } else {
                backgrounded
            }
        }
        let shadowed = clipped.refinelElementShadow(shadow)
        let bordered = Group {
            if let borderWidth, borderWidth > 0 {
                shadowed.overlay(
                    RoundedRectangle(cornerRadius: radius ?? 0, style: .continuous)
                        .strokeBorder(borderColor ?? Color.primary, lineWidth: borderWidth)
                )
            } else {
                shadowed
            }
        }
        let spaced = Group {
            if let margin, margin > 0 {
                bordered.padding(margin)
            } else {
                bordered
            }
        }

        spaced
            .onChange(of: externalValue) { _, incoming in
                if let echoIndex = pendingEchoValues.firstIndex(of: incoming) {
                    pendingEchoValues.removeSubrange(0...echoIndex)
                    return
                }
                pendingEchoValues.removeAll()
                if localText != incoming {
                    localText = incoming
                }
            }
            .onChange(of: stateName) { _, _ in
                pendingEchoValues.removeAll()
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

private struct RefinelCornerRadii {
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

private struct RefinelEdgeBorders {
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

private struct RefinelBackdropBlurModifier: ViewModifier {
    let radius: CGFloat

    @ViewBuilder
    func body(content: Content) -> some View {
        if radius <= 0 {
            content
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

private struct RefinelEdgeBorderModifier: ViewModifier {
    let borders: RefinelEdgeBorders
    let color: Color
    let corners: RefinelCornerRadii

    @ViewBuilder
    func body(content: Content) -> some View {
        if !borders.anyPositive {
            content
        } else if borders.isUniform {
            content.overlay(corners.shape.strokeBorder(color, lineWidth: borders.top))
        } else {
            content
                .overlay(alignment: .top) {
                    if borders.top > 0 { Rectangle().fill(color).frame(height: borders.top) }
                }
                .overlay(alignment: .bottom) {
                    if borders.bottom > 0 { Rectangle().fill(color).frame(height: borders.bottom) }
                }
                .overlay(alignment: .leading) {
                    if borders.left > 0 { Rectangle().fill(color).frame(width: borders.left) }
                }
                .overlay(alignment: .trailing) {
                    if borders.right > 0 { Rectangle().fill(color).frame(width: borders.right) }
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
        if abs(staticRotate) > 0.0001 {
            scaled.rotationEffect(.degrees(staticRotate))
        } else {
            scaled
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
