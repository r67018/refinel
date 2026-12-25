import SwiftUI
import Foundation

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
    var isHorizontal: Bool = true

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        if isHorizontal {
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
        } else {
            let maxHeight = proposal.height ?? .infinity
            var colWidth: CGFloat = 0
            var colHeight: CGFloat = 0
            var totalWidth: CGFloat = 0
            var totalHeight: CGFloat = 0
            for subview in subviews {
                let size = subview.sizeThatFits(.unspecified)
                let needed = colHeight == 0 ? size.height : colHeight + spacing + size.height
                if needed > maxHeight && colHeight > 0 {
                    totalHeight = max(totalHeight, colHeight)
                    totalWidth += colWidth + spacing
                    colHeight = size.height
                    colWidth = size.width
                } else {
                    colHeight = needed
                    colWidth = max(colWidth, size.width)
                }
            }
            totalHeight = max(totalHeight, colHeight)
            totalWidth += colWidth
            return CGSize(width: totalWidth, height: totalHeight)
        }
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        if isHorizontal {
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
        } else {
            var x = bounds.minX
            var y = bounds.minY
            var colWidth: CGFloat = 0
            for subview in subviews {
                let size = subview.sizeThatFits(.unspecified)
                if y > bounds.minY && y + size.height > bounds.maxY {
                    y = bounds.minY
                    x += colWidth + spacing
                    colWidth = 0
                }
                subview.place(at: CGPoint(x: x, y: y), proposal: ProposedViewSize(size))
                y += size.height + spacing
                colWidth = max(colWidth, size.width)
            }
        }
    }
}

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

struct RefinelImageView: View {
    let src: String
    let fit: ContentMode?

    var body: some View {
        if src.hasPrefix("http://") || src.hasPrefix("https://") {
            AsyncImage(url: URL(string: src)) { phase in
                if let image = phase.image {
                    styled(image)
                } else {
                    Color.secondary.opacity(0.12)
                }
            }
        } else {
            styled(Image(Self.assetName(from: src)))
        }
    }

    @ViewBuilder
    private func styled(_ image: Image) -> some View {
        switch fit {
        case .fit:
            image.resizable().scaledToFit()
        case .fill:
            image.resizable().scaledToFill()
        case nil:
            image.resizable()
        }
    }

    private static func assetName(from src: String) -> String {
        let last = src.split(separator: "/").last.map(String.init) ?? src
        if let dot = last.lastIndex(of: "."), dot != last.startIndex {
            return String(last[..<dot])
        }
        return last
    }
}

enum RefinelDateHelper {
    static func parseISO(_ raw: String) -> Date? {
        let fmt = DateFormatter()
        fmt.locale = Locale(identifier: "en_US_POSIX")
        fmt.dateFormat = "yyyy-MM-dd"
        return fmt.date(from: raw)
    }

    static func formatISO(_ date: Date) -> String {
        let fmt = DateFormatter()
        fmt.locale = Locale(identifier: "en_US_POSIX")
        fmt.dateFormat = "yyyy-MM-dd"
        return fmt.string(from: date)
    }

    static func isoBinding(_ iso: Binding<String>) -> Binding<Date> {
        Binding(
            get: { parseISO(iso.wrappedValue) ?? Date() },
            set: { iso.wrappedValue = formatISO($0) }
        )
    }
}

struct RefinelDatePickerView: View {
    let selection: Binding<Date>
    let minDate: String?
    let maxDate: String?
    var placeholder: String? = nil
    var isEmpty: Bool = false
    var placeholderColor: Color = .primary

    var body: some View {
        let minD = minDate.flatMap(RefinelDateHelper.parseISO)
        let maxD = maxDate.flatMap(RefinelDateHelper.parseISO)
        let picker = SwiftUI.Group {
            if let lo = minD, let hi = maxD, lo <= hi {
                DatePicker("", selection: selection, in: lo...hi, displayedComponents: .date)
            } else if let lo = minD {
                DatePicker("", selection: selection, in: lo..., displayedComponents: .date)
            } else if let hi = maxD {
                DatePicker("", selection: selection, in: ...hi, displayedComponents: .date)
            } else {
                DatePicker("", selection: selection, displayedComponents: .date)
            }
        }
        if isEmpty, let placeholder, !placeholder.isEmpty {
            ZStack(alignment: .leading) {
                picker.opacity(0.02)
                Text(placeholder)
                    .foregroundStyle(placeholderColor.opacity(0.5))
                    .allowsHitTesting(false)
            }
        } else {
            picker
        }
    }
}

public enum RefinelExternalURL {
    public static func validated(_ raw: String) -> URL? {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty,
              !trimmed.unicodeScalars.contains(where: { CharacterSet.controlCharacters.contains($0) }) else {
            return nil
        }
        let lower = trimmed.lowercased()
        if lower.hasPrefix("http://") || lower.hasPrefix("https://") {
            guard let url = URL(string: trimmed),
                  let host = url.host,
                  !host.isEmpty else {
                return nil
            }
            return url
        } else if lower.hasPrefix("mailto:") {
            let rest = trimmed.dropFirst("mailto:".count)
            guard !rest.isEmpty, let url = URL(string: trimmed) else { return nil }
            return url
        } else if lower.hasPrefix("tel:") {
            let rest = trimmed.dropFirst("tel:".count)
            guard !rest.isEmpty, let url = URL(string: trimmed) else { return nil }
            return url
        }
        return nil
    }
}

struct RefinelFlexKey: LayoutValueKey {
    static let defaultValue: CGFloat = 0
}

struct RefinelFlexStackLayout: Layout {
    let isHorizontal: Bool
    let spacing: CGFloat
    let crossAlignment: Alignment

    init(isHorizontal: Bool, spacing: CGFloat = 0, crossAlignment: Alignment = .center) {
        self.isHorizontal = isHorizontal
        self.spacing = spacing
        self.crossAlignment = crossAlignment
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        guard !subviews.isEmpty else { return .zero }
        let totalSpacing = spacing * CGFloat(Swift.max(0, subviews.count - 1))
        let proposedMain = isHorizontal ? proposal.width : proposal.height
        let proposedCross = isHorizontal ? proposal.height : proposal.width
        let crossProposal = proposedCross.flatMap { $0.isFinite ? $0 : nil }

        guard let availMain = proposedMain, availMain.isFinite else {
            var mainTotal: CGFloat = 0
            var maxCross: CGFloat = 0
            let subProp = isHorizontal
                ? ProposedViewSize(width: nil, height: crossProposal)
                : ProposedViewSize(width: crossProposal, height: nil)
            for subview in subviews {
                let sz = subview.sizeThatFits(subProp)
                mainTotal += isHorizontal ? sz.width : sz.height
                maxCross = Swift.max(maxCross, isHorizontal ? sz.height : sz.width)
            }
            mainTotal += totalSpacing
            return isHorizontal
                ? CGSize(width: mainTotal, height: maxCross)
                : CGSize(width: maxCross, height: mainTotal)
        }

        var usedMain: CGFloat = 0
        var maxCross: CGFloat = 0
        var totalWeight: CGFloat = 0

        for subview in subviews {
            let w = subview[RefinelFlexKey.self]
            if w > 0 {
                totalWeight += w
            } else {
                let rem = Swift.max(0, availMain - totalSpacing - usedMain)
                let subProp = isHorizontal
                    ? ProposedViewSize(width: rem, height: crossProposal)
                    : ProposedViewSize(width: crossProposal, height: rem)
                let sz = subview.sizeThatFits(subProp)
                usedMain += isHorizontal ? sz.width : sz.height
                maxCross = Swift.max(maxCross, isHorizontal ? sz.height : sz.width)
            }
        }

        var flexMainTotal: CGFloat = 0
        if totalWeight > 0 {
            let remaining = Swift.max(0, availMain - totalSpacing - usedMain)
            for subview in subviews {
                let w = subview[RefinelFlexKey.self]
                if w > 0 {
                    let share = remaining * (w / totalWeight)
                    let subProp = isHorizontal
                        ? ProposedViewSize(width: share, height: crossProposal)
                        : ProposedViewSize(width: crossProposal, height: share)
                    let sz = subview.sizeThatFits(subProp)
                    flexMainTotal += share
                    maxCross = Swift.max(maxCross, isHorizontal ? sz.height : sz.width)
                }
            }
        }

        let finalMain = usedMain + flexMainTotal + totalSpacing
        return isHorizontal
            ? CGSize(width: finalMain, height: maxCross)
            : CGSize(width: maxCross, height: finalMain)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        guard !subviews.isEmpty else { return }
        let totalSpacing = spacing * CGFloat(Swift.max(0, subviews.count - 1))
        let availMain = isHorizontal ? bounds.width : bounds.height
        let availCross = isHorizontal ? bounds.height : bounds.width

        var sizes = Array(repeating: CGSize.zero, count: subviews.count)
        var usedMain: CGFloat = 0
        var totalWeight: CGFloat = 0

        for (idx, subview) in subviews.enumerated() {
            let w = subview[RefinelFlexKey.self]
            if w > 0 {
                totalWeight += w
            } else {
                let rem = Swift.max(0, availMain - totalSpacing - usedMain)
                let subProp = isHorizontal
                    ? ProposedViewSize(width: rem, height: availCross)
                    : ProposedViewSize(width: availCross, height: rem)
                let sz = subview.sizeThatFits(subProp)
                sizes[idx] = sz
                usedMain += isHorizontal ? sz.width : sz.height
            }
        }

        if totalWeight > 0 {
            let remaining = Swift.max(0, availMain - totalSpacing - usedMain)
            for (idx, subview) in subviews.enumerated() {
                let w = subview[RefinelFlexKey.self]
                if w > 0 {
                    let share = remaining * (w / totalWeight)
                    let subProp = isHorizontal
                        ? ProposedViewSize(width: share, height: availCross)
                        : ProposedViewSize(width: availCross, height: share)
                    let sz = subview.sizeThatFits(subProp)
                    sizes[idx] = isHorizontal
                        ? CGSize(width: share, height: sz.height)
                        : CGSize(width: sz.width, height: share)
                }
            }
        }

        var cursor = isHorizontal ? bounds.minX : bounds.minY
        for (idx, subview) in subviews.enumerated() {
            let sz = sizes[idx]
            let mainLen = isHorizontal ? sz.width : sz.height
            let crossLen = isHorizontal ? sz.height : sz.width
            if isHorizontal {
                let crossOffset: CGFloat
                switch crossAlignment.vertical {
                case .top:
                    crossOffset = bounds.minY
                case .bottom:
                    crossOffset = bounds.maxY - crossLen
                default:
                    crossOffset = bounds.minY + (availCross - crossLen) / 2
                }
                subview.place(
                    at: CGPoint(x: cursor, y: crossOffset),
                    proposal: ProposedViewSize(width: mainLen, height: crossLen)
                )
            } else {
                let crossOffset: CGFloat
                switch crossAlignment.horizontal {
                case .leading:
                    crossOffset = bounds.minX
                case .trailing:
                    crossOffset = bounds.maxX - crossLen
                default:
                    crossOffset = bounds.minX + (availCross - crossLen) / 2
                }
                subview.place(
                    at: CGPoint(x: crossOffset, y: cursor),
                    proposal: ProposedViewSize(width: crossLen, height: mainLen)
                )
            }
            cursor += mainLen + spacing
        }
    }
}

struct RefinelRadialGradientView: View {
    let stops: [Gradient.Stop]

    var body: some View {
        GeometryReader { proxy in
            RadialGradient(
                stops: stops,
                center: .center,
                startRadius: 0,
                endRadius: Swift.max(0.001, Swift.min(proxy.size.width, proxy.size.height) / 2.0)
            )
        }
    }
}

struct RefinelBorderSideMask: Shape {
    let top: Bool
    let right: Bool
    let bottom: Bool
    let left: Bool

    func path(in rect: CGRect) -> Path {
        var path = Path()
        let mid = CGPoint(x: rect.midX, y: rect.midY)
        if top {
            path.move(to: CGPoint(x: rect.minX, y: rect.minY))
            path.addLine(to: CGPoint(x: rect.maxX, y: rect.minY))
            path.addLine(to: mid)
            path.closeSubpath()
        }
        if right {
            path.move(to: CGPoint(x: rect.maxX, y: rect.minY))
            path.addLine(to: CGPoint(x: rect.maxX, y: rect.maxY))
            path.addLine(to: mid)
            path.closeSubpath()
        }
        if bottom {
            path.move(to: CGPoint(x: rect.maxX, y: rect.maxY))
            path.addLine(to: CGPoint(x: rect.minX, y: rect.maxY))
            path.addLine(to: mid)
            path.closeSubpath()
        }
        if left {
            path.move(to: CGPoint(x: rect.minX, y: rect.maxY))
            path.addLine(to: CGPoint(x: rect.minX, y: rect.minY))
            path.addLine(to: mid)
            path.closeSubpath()
        }
        return path
    }
}

struct RefinelConditionalClipModifier<S: Shape>: ViewModifier {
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

public func refinelA11yTraits(_ role: String) -> AccessibilityTraits {
    switch role {
    case "header":
        return .isHeader
    case "button":
        return .isButton
    case "image":
        return .isImage
    default:
        return []
    }
}

struct RefinelConditionalAspectRatioModifier: ViewModifier {
    let ratio: CGFloat?

    @ViewBuilder
    func body(content: Content) -> some View {
        if let ratio {
            content
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .aspectRatio(ratio, contentMode: .fit)
        } else {
            content
        }
    }
}
