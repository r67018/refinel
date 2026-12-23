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
}

private func subtreeHasPercentSize(_ node: RenderNode) -> Bool {
    if case .percent = node.prop(named: "width")?.value { return true }
    if case .percent = node.prop(named: "height")?.value { return true }
    return node.children.contains(where: subtreeHasPercentSize)
}

public enum RefinelCanvasCoordinateSpace {
    public static let name = "refinel-canvas"
}

public struct RefinelNodeFramePreferenceKey: PreferenceKey {
    public static let defaultValue: [String: CGRect] = [:]

    public static func reduce(value: inout [String: CGRect], nextValue: () -> [String: CGRect]) {
        value.merge(nextValue(), uniquingKeysWith: { _, latest in latest })
    }
}

/// Typography descriptor and SwiftUI `Font` resolver shared between renderer, inspector, and tests.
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
/// merging 60fps in-memory preview overrides and supporting Run, Edit, and Comparison modes.
public struct RefinelNodeRenderer: View {
    public let node: RenderNode
    public let client: RefinelDevClient
    public let isRoot: Bool
    public let allowEditing: Bool
    public let applyPreviewOverrides: Bool
    public let onInvokeAction: ((String, [RuntimeValue]) -> Void)?
    public let onSetState: ((String, RuntimeValue) -> Void)?

    @Environment(\.colorScheme) private var environmentColorScheme

    public init(
        node: RenderNode,
        client: RefinelDevClient,
        isRoot: Bool = false,
        allowEditing: Bool = true,
        applyPreviewOverrides: Bool = true,
        onInvokeAction: ((String, [RuntimeValue]) -> Void)? = nil,
        onSetState: ((String, RuntimeValue) -> Void)? = nil
    ) {
        self.node = node
        self.client = client
        self.isRoot = isRoot
        #if os(iOS)
        self.allowEditing = false
        #else
        self.allowEditing = allowEditing
        #endif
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

    private var isEditModeActive: Bool {
        #if os(iOS)
        return false
        #else
        return allowEditing && client.isEditMode
        #endif
    }

    private var isSelected: Bool {
        #if os(iOS)
        return false
        #else
        return isEditModeActive && client.selectedNodeID == node.id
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
        } else {
            #if os(iOS)
            renderedBody(props: resolvedProps).modifier(
                RefinelNodeMotion(
                    props: resolvedProps,
                    replayToken: client.animationReplayToken(for: node)
                )
            )
            #else
            renderedBody(props: resolvedProps).modifier(
                RefinelNodeMotion(
                    props: resolvedProps,
                    replayToken: client.animationReplayToken(for: node)
                )
            )
                .background {
                    if allowEditing {
                        GeometryReader { proxy in
                            Color.clear.preference(
                                key: RefinelNodeFramePreferenceKey.self,
                                value: [node.id: proxy.frame(in: .named(RefinelCanvasCoordinateSpace.name))]
                            )
                        }
                    }
                }
            #endif
        }
    }

    @ViewBuilder
    private func renderedBody(props: [String: ResolvedPropValue]) -> some View {
        switch node.kind {
        case "vstack":
            let alignment = horizontalAlignment(from: keywordValue(props["align"]))
            let spacing = numberValue(props["gap"]) ?? 0
            containerStyled(
                VStack(alignment: alignment, spacing: spacing) {
                    ForEach(node.children) { child in
                        childRenderer(for: child, isRoot: false)
                    }
                },
                props: props,
                alignment: boxAlignment(from: keywordValue(props["align"]))
            )

        case "hstack":
            let alignment = verticalAlignment(from: keywordValue(props["align"]))
            let spacing = numberValue(props["gap"]) ?? 0
            containerStyled(
                HStack(alignment: alignment, spacing: spacing) {
                    ForEach(node.children) { child in
                        childRenderer(for: child, isRoot: false)
                    }
                },
                props: props,
                alignment: boxAlignment(from: keywordValue(props["align"]))
            )

        case "box":
            let alignment = boxAlignment(from: keywordValue(props["align"]))
            containerStyled(
                ZStack(alignment: alignment) {
                    ForEach(node.children) { child in
                        childRenderer(for: child, isRoot: false)
                    }
                },
                props: props,
                alignment: alignment
            )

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
            let bgColor = colorValue(props["bg"])
            let radiusVal = numberValue(props["radius"])
            let borderVal = numberValue(props["border"])
            let borderColor = colorValue(props["border-color"])
            let shadowVal = numberValue(props["shadow"])
            let wrap = RefinelTextWrap.resolve(props["wrap"])

            let baseText = Group {
                if let iconName {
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

            optionalLeafBox(
                baseText.modifier(RefinelTextWrapModifier(wrap: wrap)),
                padding: paddingVal,
                margin: marginVal,
                width: widthVal,
                height: heightVal,
                widthPercent: widthPercentVal,
                heightPercent: heightPercentVal,
                bg: bgColor,
                radius: radiusVal,
                borderWidth: borderVal,
                borderColor: borderColor,
                shadow: shadowVal,
                isRoot: isRoot
            )
            .refinelEditSelection(
                nodeID: node.id,
                cornerRadius: radiusVal ?? 6,
                isEditMode: isEditModeActive,
                isSelected: isSelected,
                isRoot: isRoot,
                interceptTapWithGesture: true,
                onSelect: { client.selectNode(node.id) }
            )
            .id(node.id)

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
                #if !os(iOS)
                if isEditModeActive {
                    client.selectNode(node.id)
                    return
                }
                #endif
                if let action {
                    triggerAction(action.name, args: action.args)
                }
                if client.hasAnimationTrigger(event: "tap", sourceId: sourceID) {
                    triggerAnimationEvent(event: "tap", sourceId: sourceID)
                }
            } label: {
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
                    shadow: shadowVal
                )
            }
            .buttonStyle(.plain)
            .id(node.id)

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
                nodeID: node.id,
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
                isEditMode: isEditModeActive,
                isSelected: isSelected,
                onSelect: { client.selectNode(node.id) },
                onSetState: { name, value in
                    triggerSetState(name: name, value: value)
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
            let widthVal = numberValue(props["width"]) ?? 200
            let heightVal = numberValue(props["height"]) ?? 140
            let radiusVal = numberValue(props["radius"]) ?? 0
            let fitKw = keywordValue(props["fit"]) ?? "cover"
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
            AsyncImage(url: imageURL) { phase in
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
                        Color.secondary.opacity(0.12)
                        Image(systemName: "photo")
                            .foregroundStyle(.secondary)
                    }
                }
            }
            .frame(width: widthVal, height: heightVal)
            .clipped()
            .clipShape(RoundedRectangle(cornerRadius: radiusVal, style: .continuous))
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
            ZStack(alignment: .topLeading) {
                TextEditor(text: Binding(
                    get: { bound?.value ?? "" },
                    set: { next in
                        if let name = bound?.stateName {
                            triggerSetState(name: name, value: .string(next))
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
            SecureField(placeholder, text: Binding(
                get: { bound?.value ?? "" },
                set: { next in
                    if let name = bound?.stateName {
                        triggerSetState(name: name, value: .string(next))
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
            Text(node.kind)
                .font(.caption.monospaced())
                .foregroundStyle(.secondary)
                .id(node.id)
        }
    }

    private func childRenderer(for child: RenderNode, isRoot: Bool) -> RefinelNodeRenderer {
        RefinelNodeRenderer(
            node: child,
            client: client,
            isRoot: isRoot,
            allowEditing: allowEditing,
            applyPreviewOverrides: applyPreviewOverrides,
            onInvokeAction: onInvokeAction,
            onSetState: onSetState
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
    private func containerStyled<Content: View>(
        _ content: Content,
        props: [String: ResolvedPropValue],
        alignment: Alignment
    ) -> some View {
        let paddingVal = numberValue(props["padding"]) ?? 0
        let marginVal = numberValue(props["margin"]) ?? 0
        let widthVal = numberValue(props["width"])
        let heightVal = numberValue(props["height"])
        let widthPercentVal = isRoot ? nil : percentValue(props["width"])
        let heightPercentVal = isRoot ? nil : percentValue(props["height"])
        let bgColor = colorValue(props["bg"])
        let radiusVal = numberValue(props["radius"]) ?? 0
        let borderWidth = numberValue(props["border"]) ?? 0
        let borderColor = colorValue(props["border-color"]) ?? Color.primary
        let shadowVal = numberValue(props["shadow"])

        let padded = provideParentSizeIfNeeded(content, alignment: alignment).padding(paddingVal)
        let framed = applyContainerFrame(
            padded,
            width: widthVal,
            height: heightVal,
            alignment: alignment,
            isRoot: isRoot
        )
        let percentFramed = framed.refinelPercentSize(
            widthPercent: widthPercentVal,
            heightPercent: heightPercentVal,
            alignment: alignment
        )
        let backgrounded = percentFramed.background(bgColor ?? Color.clear)
        let decorated = Group {
            if radiusVal > 0 {
                backgrounded.clipShape(RoundedRectangle(cornerRadius: radiusVal, style: .continuous))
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
        let bordered = Group {
            if borderWidth > 0 {
                shadowed.overlay(
                    RoundedRectangle(cornerRadius: radiusVal, style: .continuous)
                        .strokeBorder(borderColor, lineWidth: borderWidth)
                )
            } else {
                shadowed
            }
        }
        let spaced = Group {
            if marginVal > 0 {
                bordered.padding(marginVal)
            } else {
                bordered
            }
        }

        spaced
            .refinelEditSelection(
                nodeID: node.id,
                cornerRadius: radiusVal,
                isEditMode: isEditModeActive,
                isSelected: isSelected,
                isRoot: isRoot,
                interceptTapWithGesture: true,
                onSelect: { client.selectNode(node.id) }
            )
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
        bg: Color?,
        radius: CGFloat?,
        borderWidth: CGFloat?,
        borderColor: Color?,
        shadow: CGFloat?,
        isRoot: Bool
    ) -> some View {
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
        let step2 = step2Fixed.refinelPercentSize(
            widthPercent: widthPercent,
            heightPercent: heightPercent
        )
        let step3 = Group {
            if let bg {
                step2.background(bg)
            } else {
                step2
            }
        }
        let clipped = Group {
            if let radius {
                step3.clipShape(RoundedRectangle(cornerRadius: radius, style: .continuous))
            } else {
                step3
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
        shadow: CGFloat?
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
        let framed = framedFixed.refinelPercentSize(
            widthPercent: widthPercent,
            heightPercent: heightPercent
        )

        let styled = framed
            .background(bgColor ?? Color.clear)
            .clipShape(RoundedRectangle(cornerRadius: radius, style: .continuous))
            .refinelElementShadow(shadow)
        let bordered = Group {
            if let borderWidth, borderWidth > 0 {
                styled.overlay(
                    RoundedRectangle(cornerRadius: radius, style: .continuous)
                        .strokeBorder(borderColor ?? Color.primary, lineWidth: borderWidth)
                )
            } else {
                styled
            }
        }
        bordered
            .padding(margin ?? 0)
            .refinelEditSelection(
                nodeID: node.id,
                cornerRadius: radius,
                isEditMode: isEditModeActive,
                isSelected: isSelected,
                isRoot: false,
                interceptTapWithGesture: false,
                onSelect: {}
            )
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
        case .percent, .color, .action: return nil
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
        case "center": return .center
        case "trailing", "right": return .trailing
        default: return .leading
        }
    }

    private func verticalAlignment(from keyword: String?) -> VerticalAlignment {
        switch keyword?.lowercased() {
        case "top": return .top
        case "bottom": return .bottom
        default: return .center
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
        default: return .leading
        }
    }
}

// MARK: - Live TextField View

private struct RefinelTextFieldView: View {
    let nodeID: String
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
    let isEditMode: Bool
    let isSelected: Bool
    let onSelect: () -> Void
    let onSetState: (String, RuntimeValue) -> Void
    let onSubmit: (() -> Void)?

    @State private var localText: String
    @State private var pendingEchoValues: [String] = []
    @FocusState private var isFocused: Bool

    init(
        nodeID: String,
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
        isEditMode: Bool,
        isSelected: Bool,
        onSelect: @escaping () -> Void,
        onSetState: @escaping (String, RuntimeValue) -> Void,
        onSubmit: (() -> Void)?
    ) {
        self.nodeID = nodeID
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
        self.isEditMode = isEditMode
        self.isSelected = isSelected
        self.onSelect = onSelect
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

        let baseField = Group {
            if let align {
                TextField(placeholder, text: binding)
                    .textFieldStyle(.plain)
                    .font(font)
                    .foregroundStyle(fgColor ?? Color.primary)
                    .multilineTextAlignment(align)
                    .focused($isFocused)
            } else {
                TextField(placeholder, text: binding)
                    .textFieldStyle(.plain)
                    .font(font)
                    .foregroundStyle(fgColor ?? Color.primary)
                    .focused($isFocused)
            }
        }
        .onSubmit {
            if !isEditMode {
                onSubmit?()
            }
        }
        #if !os(iOS)
        let effectiveField = baseField.allowsHitTesting(!isEditMode)
        #else
        let effectiveField = baseField
        #endif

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
            #if !os(iOS)
            .overlay {
                if isEditMode {
                    Color.clear
                        .contentShape(Rectangle())
                        .onTapGesture {
                            onSelect()
                        }
                }
            }
            #endif
            .refinelEditSelection(
                nodeID: nodeID,
                cornerRadius: radius ?? 6,
                isEditMode: isEditMode,
                isSelected: isSelected,
                isRoot: isRoot,
                interceptTapWithGesture: false,
                onSelect: onSelect
            )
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
            #if !os(iOS)
            .onChange(of: isEditMode) { _, editing in
                if editing {
                    isFocused = false
                }
            }
            #endif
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

// MARK: - Dashed Edit Selection Outline

private extension View {
    @ViewBuilder
    func refinelEditSelection(
        nodeID: String,
        cornerRadius: CGFloat,
        isEditMode: Bool,
        isSelected: Bool,
        isRoot: Bool,
        interceptTapWithGesture: Bool,
        onSelect: @escaping () -> Void
    ) -> some View {
        #if os(iOS)
        self
        #else
        self.modifier(EditSelectionModifier(
            nodeID: nodeID,
            cornerRadius: cornerRadius,
            isEditMode: isEditMode,
            isSelected: isSelected,
            isRoot: isRoot,
            interceptTapWithGesture: interceptTapWithGesture,
            onSelect: onSelect
        ))
        #endif
    }
}

#if !os(iOS)
private struct EditSelectionModifier: ViewModifier {
    let nodeID: String
    let cornerRadius: CGFloat
    let isEditMode: Bool
    let isSelected: Bool
    let isRoot: Bool
    let interceptTapWithGesture: Bool
    let onSelect: () -> Void

    @State private var isHovered: Bool = false

    private var showSelectionOutline: Bool {
        isEditMode && isSelected
    }

    private var showHoverOutline: Bool {
        isEditMode && !isSelected && isHovered && !isRoot
    }

    private var outlinePadding: CGFloat {
        isRoot ? 4 : -3.5
    }

    private var outlineCornerRadius: CGFloat {
        if isRoot {
            return cornerRadius > 0.5 ? max(cornerRadius - 4, 6) : 8
        }
        return cornerRadius > 0.5 ? cornerRadius + 3.5 : 6
    }

    func body(content: Content) -> some View {
        let decorated = content
            .overlay {
                if showSelectionOutline || showHoverOutline {
                    RoundedRectangle(cornerRadius: outlineCornerRadius, style: .continuous)
                        .stroke(
                            showSelectionOutline
                                ? Color.accentColor
                                : Color.accentColor.opacity(0.48),
                            style: StrokeStyle(
                                lineWidth: showSelectionOutline ? 1.5 : 1.25,
                                lineCap: .round,
                                dash: showSelectionOutline ? [5.5, 4.0] : [5.0, 4.0]
                            )
                        )
                        .padding(outlinePadding)
                        .allowsHitTesting(false)
                }
            }
            .animation(RefinelMotion.selectionSnappy, value: showSelectionOutline)
            .animation(RefinelMotion.selectionSnappy, value: showHoverOutline)
            .overlay(alignment: .topLeading) {
                ZStack(alignment: .topLeading) {
                    if showSelectionOutline {
                        Text(nodeID)
                            .font(.system(size: 10, weight: .semibold, design: .monospaced))
                            .lineLimit(1)
                            .foregroundStyle(.white)
                            .padding(.horizontal, 8)
                            .padding(.vertical, 3)
                            .background(Color.accentColor, in: Capsule())
                            .fixedSize()
                            .shadow(color: Color.black.opacity(0.08), radius: 1.5, y: 0.5)
                            .shadow(color: Color.black.opacity(0.18), radius: 5, y: 2)
                            .padding(isRoot ? 12 : 0)
                            .offset(y: isRoot ? 0 : -26)
                            .allowsHitTesting(false)
                            .transition(RefinelMotion.selectionPillTransition)
                    }
                }
                .animation(RefinelMotion.selectionSnappy, value: showSelectionOutline)
            }
            .onHover { hovering in
                isHovered = isEditMode ? hovering : false
            }
            .onChange(of: isEditMode) { _, editing in
                if !editing {
                    isHovered = false
                }
            }

        if interceptTapWithGesture {
            decorated
                .contentShape(Rectangle())
                .gesture(
                    TapGesture().onEnded {
                        onSelect()
                    },
                    including: isEditMode ? .all : .subviews
                )
        } else {
            decorated
        }
    }
}
#endif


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
