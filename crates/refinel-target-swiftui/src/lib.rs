use refinel_core::ast::{
    ActionDecl, App, BinaryOp, EnumDecl, Expr, FnDecl, FunctionScope, LiteralValue, Pattern,
    PropValue, RecordDecl, Screen, ScreenChangeHookDecl, ScreenHookDecl, Stmt, TokenCategory,
    UnaryOp, ValueType, ViewKind, ViewNode, is_builtin_pure_fn,
};
use refinel_core::sexpr::format_number;
use refinel_core::{
    AlignAnchor, AxisAlign, CompileError, CompiledBundle, MainAxisJustify, ScrollAxis,
    TargetCompiler, TargetId, TextWrap, VIEWPORT_HEIGHT_VAR, VIEWPORT_WIDTH_VAR,
    capability_supported_on, format_decimal, infer_expr_type, parse_aspect_ratio_str,
    screen_actions_or_ticks_use_viewport, screen_uses_viewport, stmt_contains_async_capability,
    stmt_uses_viewport, topo_sort_deriveds, verify_app_for_target,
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
}

struct RefinelDatePickerView: View {
    let selection: Binding<Date>
    let minDate: String?
    let maxDate: String?

    var body: some View {
        let minD = minDate.flatMap(RefinelDateHelper.parseISO)
        let maxD = maxDate.flatMap(RefinelDateHelper.parseISO)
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
"#
    .to_string()
}

fn emit_icons_file() -> String {
    let mut out = String::new();
    out.push_str("import SwiftUI\nimport Foundation\n\n");
    out.push_str("struct RefinelVectorIconShape {\n");
    out.push_str("    let filled: Bool\n");
    out.push_str("    let draw: (inout Path) -> Void\n");
    out.push_str("}\n\n");
    out.push_str("struct RefinelVectorIcon: View {\n");
    out.push_str("    let name: String\n");
    out.push_str("    let size: CGFloat\n");
    out.push_str("    var color: Color = .primary\n");
    out.push_str("    let shapes: [RefinelVectorIconShape]\n\n");
    out.push_str("    init(name: String, size: CGFloat, color: Color = .primary, shapes: [RefinelVectorIconShape]) {\n");
    out.push_str("        self.name = name\n");
    out.push_str("        self.size = size\n");
    out.push_str("        self.color = color\n");
    out.push_str("        self.shapes = shapes\n");
    out.push_str("    }\n\n");
    out.push_str("    init(name: String, size: CGFloat, color: Color = .primary, draw: @escaping (inout Path) -> Void) {\n");
    out.push_str("        self.name = name\n");
    out.push_str("        self.size = size\n");
    out.push_str("        self.color = color\n");
    out.push_str("        self.shapes = [RefinelVectorIconShape(filled: false, draw: draw)]\n");
    out.push_str("    }\n\n");
    out.push_str("    var body: some View {\n");
    out.push_str("        Canvas { context, canvasSize in\n");
    out.push_str("            let scale = min(canvasSize.width, canvasSize.height) / 24.0\n");
    out.push_str("            let transform = CGAffineTransform(scaleX: scale, y: scale)\n");
    out.push_str("            let strokeStyle = StrokeStyle(\n");
    out.push_str("                lineWidth: max(1.0, 2.0 * scale),\n");
    out.push_str("                lineCap: .round,\n");
    out.push_str("                lineJoin: .round\n");
    out.push_str("            )\n");
    out.push_str("            for shape in shapes {\n");
    out.push_str("                var path = Path()\n");
    out.push_str("                shape.draw(&path)\n");
    out.push_str("                let scaled = path.applying(transform)\n");
    out.push_str("                if shape.filled {\n");
    out.push_str("                    context.fill(scaled, with: .color(color))\n");
    out.push_str("                } else {\n");
    out.push_str("                    context.stroke(scaled, with: .color(color), style: strokeStyle)\n");
    out.push_str("                }\n");
    out.push_str("            }\n");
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
    out.push_str("    public static func substring(_ s: String, _ start: Int, _ end: Int) -> String {\n");
    out.push_str("        let scalars = Array(s.unicodeScalars)\n");
    out.push_str("        let n = scalars.count\n");
    out.push_str("        let lo = Swift.min(Swift.max(start, 0), n)\n");
    out.push_str("        let hi = Swift.min(Swift.max(end, lo), n)\n");
    out.push_str("        return String(String.UnicodeScalarView(scalars[lo..<hi]))\n");
    out.push_str("    }\n\n");
    out.push_str("    public static func indexOf(_ s: String, _ needle: String) -> Int {\n");
    out.push_str("        if needle.isEmpty { return 0 }\n");
    out.push_str("        let hay = Array(s.unicodeScalars)\n");
    out.push_str("        let pat = Array(needle.unicodeScalars)\n");
    out.push_str("        if pat.count > hay.count { return -1 }\n");
    out.push_str("        let limit = hay.count - pat.count\n");
    out.push_str("        for i in 0...limit {\n");
    out.push_str("            var matched = true\n");
    out.push_str("            for j in 0..<pat.count {\n");
    out.push_str("                if hay[i + j] != pat[j] {\n");
    out.push_str("                    matched = false\n");
    out.push_str("                    break\n");
    out.push_str("                }\n");
    out.push_str("            }\n");
    out.push_str("            if matched { return i }\n");
    out.push_str("        }\n");
    out.push_str("        return -1\n");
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
    out.push_str("    public static func clampToInt32(_ x: Double) -> Int {\n");
    out.push_str("        if x.isNaN { return 0 }\n");
    out.push_str("        if x >= 2_147_483_647.0 { return 2_147_483_647 }\n");
    out.push_str("        if x <= -2_147_483_648.0 { return -2_147_483_648 }\n");
    out.push_str("        return Int(x)\n");
    out.push_str("    }\n\n");
    out.push_str("    public static func floor(_ x: Double) -> Int {\n");
    out.push_str("        clampToInt32(x.rounded(.down))\n");
    out.push_str("    }\n\n");
    out.push_str("    public static func ceil(_ x: Double) -> Int {\n");
    out.push_str("        clampToInt32(x.rounded(.up))\n");
    out.push_str("    }\n\n");
    out.push_str("    public static func round(_ x: Double) -> Int {\n");
    out.push_str("        if x.isNaN { return 0 }\n");
    out.push_str("        if !x.isFinite { return clampToInt32(x) }\n");
    out.push_str("        let t = x.rounded(.towardZero)\n");
    out.push_str("        let sign: Double = x < 0.0 ? -1.0 : (x > 0.0 ? 1.0 : 0.0)\n");
    out.push_str("        let r = Swift.abs(x - t) >= 0.5 ? t + sign : t\n");
    out.push_str("        return clampToInt32(r)\n");
    out.push_str("    }\n\n");
    out.push_str("    public static func sqrt(_ x: Double) -> Double {\n");
    out.push_str("        if !x.isFinite || x < 0.0 { return 0.0 }\n");
    out.push_str("        let r = x.squareRoot()\n");
    out.push_str("        return r.isFinite ? r : 0.0\n");
    out.push_str("    }\n\n");
    out.push_str("    public static func pow(_ base: Double, _ exp: Double) -> Double {\n");
    out.push_str("        let r = Foundation.pow(base, exp)\n");
    out.push_str("        return r.isFinite ? r : 0.0\n");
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
            current_view_id_expr: None,
            loop_entries: &[],
            ancestor_scroll_v: false,
            ancestor_scroll_h: false,
            parent_flex_axis: None,
            in_pure_fn: true,
            local_names: &[],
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
        .any(|c| matches!(*c, "clipboard/copy" | "haptics/impact" | "url/open"));
    let needs_local_auth = ordered_caps.contains(&"biometrics/authenticate");
    let mut has_http_get = false;
    let mut has_http_post = false;
    let mut has_http_post_json = false;
    let mut has_http_put_json = false;
    let mut has_http_patch_json = false;
    let mut has_http_delete = false;
    let mut has_storage_get = false;
    let mut has_storage_set = false;
    let mut has_storage_remove = false;
    let mut has_url_open = false;
    let mut has_device_uuid = false;
    let mut has_clock_now_ms = false;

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
            "http/put-json" => {
                permissions.push("http/put-json".to_string());
                has_http_put_json = true;
            }
            "http/patch-json" => {
                permissions.push("http/patch-json".to_string());
                has_http_patch_json = true;
            }
            "http/delete" => {
                permissions.push("http/delete".to_string());
                has_http_delete = true;
            }
            "storage/get" => {
                permissions.push("storage/get".to_string());
                has_storage_get = true;
            }
            "storage/set" => {
                permissions.push("storage/set".to_string());
                has_storage_set = true;
            }
            "storage/remove" => {
                permissions.push("storage/remove".to_string());
                has_storage_remove = true;
            }
            "url/open" => {
                permissions.push("url/open".to_string());
                has_url_open = true;
            }
            "device/uuid" => {
                permissions.push("device/uuid".to_string());
                has_device_uuid = true;
            }
            "clock/now-ms" => {
                permissions.push("clock/now-ms".to_string());
                has_clock_now_ms = true;
            }
            other => {
                return Err(CompileError::Internal(format!(
                    "unsupported capability '{other}' on target 'swiftui'"
                )));
            }
        }
    }

    if has_http_get
        || has_http_post
        || has_http_post_json
        || has_http_put_json
        || has_http_patch_json
        || has_http_delete
    {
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
        if has_http_put_json {
            out.push('\n');
            out.push_str("    public static func putJson(_ urlText: String, _ body: String, headers: [HttpHeader] = []) async -> RefinelResult<HttpResponse, HttpError> {\n");
            out.push_str("        guard let url = parseURL(urlText) else {\n");
            out.push_str("            return .err(.invalidUrl)\n");
            out.push_str("        }\n");
            out.push_str("        var request = URLRequest(url: url)\n");
            out.push_str("        request.httpMethod = \"PUT\"\n");
            out.push_str("        request.setValue(\"application/json\", forHTTPHeaderField: \"Content-Type\")\n");
            out.push_str("        applyHeaders(headers, to: &request)\n");
            out.push_str("        request.httpBody = Data(body.utf8)\n");
            out.push_str("        return await send(request)\n");
            out.push_str("    }\n");
        }
        if has_http_patch_json {
            out.push('\n');
            out.push_str("    public static func patchJson(_ urlText: String, _ body: String, headers: [HttpHeader] = []) async -> RefinelResult<HttpResponse, HttpError> {\n");
            out.push_str("        guard let url = parseURL(urlText) else {\n");
            out.push_str("            return .err(.invalidUrl)\n");
            out.push_str("        }\n");
            out.push_str("        var request = URLRequest(url: url)\n");
            out.push_str("        request.httpMethod = \"PATCH\"\n");
            out.push_str("        request.setValue(\"application/json\", forHTTPHeaderField: \"Content-Type\")\n");
            out.push_str("        applyHeaders(headers, to: &request)\n");
            out.push_str("        request.httpBody = Data(body.utf8)\n");
            out.push_str("        return await send(request)\n");
            out.push_str("    }\n");
        }
        if has_http_delete {
            out.push('\n');
            out.push_str("    public static func delete(_ urlText: String, headers: [HttpHeader] = []) async -> RefinelResult<HttpResponse, HttpError> {\n");
            out.push_str("        guard let url = parseURL(urlText) else {\n");
            out.push_str("            return .err(.invalidUrl)\n");
            out.push_str("        }\n");
            out.push_str("        var request = URLRequest(url: url)\n");
            out.push_str("        request.httpMethod = \"DELETE\"\n");
            out.push_str("        applyHeaders(headers, to: &request)\n");
            out.push_str("        return await send(request)\n");
            out.push_str("    }\n");
        }
        out.push_str("}\n");
    }

    if has_storage_get || has_storage_set || has_storage_remove {
        out.push('\n');
        out.push_str("public enum RefinelStorage {\n");
        out.push_str("    private static let keyPrefix = \"refinel.storage.\"\n");
        if has_storage_get {
            out.push('\n');
            out.push_str("    @MainActor\n");
            out.push_str("    public static func get(_ key: String) async -> Optional<String> {\n");
            out.push_str("        UserDefaults.standard.string(forKey: keyPrefix + key)\n");
            out.push_str("    }\n");
        }
        if has_storage_set {
            out.push('\n');
            out.push_str("    @MainActor\n");
            out.push_str("    public static func set(_ key: String, _ value: String) async {\n");
            out.push_str("        UserDefaults.standard.set(value, forKey: keyPrefix + key)\n");
            out.push_str("    }\n");
        }
        if has_storage_remove {
            out.push('\n');
            out.push_str("    @MainActor\n");
            out.push_str("    public static func remove(_ key: String) async {\n");
            out.push_str("        UserDefaults.standard.removeObject(forKey: keyPrefix + key)\n");
            out.push_str("    }\n");
        }
        out.push_str("}\n");
    }

    if has_url_open {
        out.push('\n');
        out.push_str("public enum RefinelUrl {\n");
        out.push_str("    @MainActor\n");
        out.push_str("    @discardableResult\n");
        out.push_str("    public static func open(_ urlText: String) async -> Bool {\n");
        out.push_str("        guard let url = RefinelExternalURL.validated(urlText) else {\n");
        out.push_str("            return false\n");
        out.push_str("        }\n");
        out.push_str("        #if os(macOS)\n");
        out.push_str("        return NSWorkspace.shared.open(url)\n");
        out.push_str("        #elseif canImport(UIKit)\n");
        out.push_str("        return await UIApplication.shared.open(url)\n");
        out.push_str("        #else\n");
        out.push_str("        return false\n");
        out.push_str("        #endif\n");
        out.push_str("    }\n");
        out.push_str("}\n");
    }

    if has_device_uuid {
        out.push('\n');
        out.push_str("public enum RefinelDevice {\n");
        out.push_str("    public static func uuid() async -> String {\n");
        out.push_str("        UUID().uuidString.lowercased()\n");
        out.push_str("    }\n");
        out.push_str("}\n");
    }

    if has_clock_now_ms {
        out.push('\n');
        out.push_str("public enum RefinelClock {\n");
        out.push_str("    public static func nowMs() async -> Double {\n");
        out.push_str("        (Date().timeIntervalSince1970 * 1000.0).rounded(.towardZero)\n");
        out.push_str("    }\n");
        out.push_str("}\n");
    }

    Ok((out, permissions))
}

fn app_uses_store(app: &App) -> bool {
    !app.states.is_empty()
        || !app.derived.is_empty()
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
        current_view_id_expr: None,
        loop_entries: &[],
        ancestor_scroll_v: false,
        ancestor_scroll_h: false,
        parent_flex_axis: None,
        in_pure_fn: false,
        local_names: &[],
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
    let mut store_types: HashMap<&str, ValueType> = app
        .states
        .iter()
        .map(|st| (st.name.as_str(), st.ty.clone()))
        .collect();
    for d in &app.derived {
        store_types.insert(d.name.as_str(), d.ty.clone());
    }
    if !app.derived.is_empty() {
        let order = topo_sort_deriveds(&app.derived).map_err(|cycle| {
            CompileError::Internal(format!("cyclic app derived state: {}", cycle.join(" -> ")))
        })?;
        for idx in order {
            let d = &app.derived[idx];
            let ident = swift_ident(&d.name);
            let ty = swift_type(&d.ty);
            let expr_code = emit_expr_coerced(&d.expr, &store_types, Some(&d.ty), &pure_ctx)?;
            out.push('\n');
            let _ = writeln!(out, "    public var {ident}: {ty} {{");
            let _ = writeln!(out, "        {expr_code}");
            out.push_str("    }\n");
        }
    }
    if !app.actions.is_empty() {
        let action_ctx = EmitCtx {
            app,
            screen: None,
            auto_await: true,
            shared_store_prefix: None,
            current_view_id_expr: None,
            loop_entries: &[],
            ancestor_scroll_v: false,
            ancestor_scroll_h: false,
            parent_flex_axis: None,
            in_pure_fn: false,
            local_names: &[],
        };
        for action in &app.actions {
            out.push('\n');
            emit_action_method_with_visibility(
                &mut out,
                action,
                &store_types,
                &action_ctx,
                "public",
            )?;
        }
    }
    out.push_str("}\n");

    Ok(out)
}

fn screen_has_lifecycle_hooks(screen: &Screen) -> bool {
    !screen.on_appear.is_empty() || !screen.on_disappear.is_empty()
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

    let any_lifecycle = app.screens.iter().any(screen_has_lifecycle_hooks);
    let mut out = String::new();
    out.push_str("import SwiftUI\n\n");
    out.push_str("public struct RefinelRootView: View {\n");
    out.push_str("    @StateObject private var store = RefinelAppStore()\n\n");
    out.push_str("    public init() {}\n\n");
    out.push_str("    public var body: some View {\n");
    out.push_str("        ZStack {\n");
    out.push_str("            ForEach(Array(store.routeStack.enumerated()), id: \\.element.id) { index, entry in\n");
    out.push_str("                let isTop = index == store.routeStack.count - 1\n");
    if any_lifecycle {
        out.push_str("                routeView(for: entry.route, isActive: isTop)\n");
    } else {
        out.push_str("                routeView(for: entry.route)\n");
    }
    out.push_str("                    .opacity(isTop ? 1 : 0)\n");
    out.push_str("                    .allowsHitTesting(isTop)\n");
    out.push_str("                    .accessibilityHidden(!isTop)\n");
    out.push_str("            }\n");
    out.push_str("        }\n");
    out.push_str("    }\n\n");
    out.push_str("    @ViewBuilder\n");
    if any_lifecycle {
        out.push_str(
            "    private func routeView(for route: RefinelRoute, isActive: Bool) -> some View {\n",
        );
    } else {
        out.push_str("    private func routeView(for route: RefinelRoute) -> some View {\n");
    }
    out.push_str("        switch route {\n");
    for screen in &app.screens {
        let case_name = route_case_name(&screen.name);
        let view_name = screen_view_name(&screen.name)?;
        let active_arg = if screen_has_lifecycle_hooks(screen) {
            Some("isActive: isActive")
        } else {
            None
        };
        if screen.params.is_empty() {
            let _ = writeln!(out, "        case .{case_name}:");
            if let Some(active_arg) = active_arg {
                let _ = writeln!(out, "            {view_name}(store: store, {active_arg})");
            } else {
                let _ = writeln!(out, "            {view_name}(store: store)");
            }
        } else {
            let bindings: Vec<String> = screen
                .params
                .iter()
                .map(|p| format!("let {}", swift_ident(&p.name)))
                .collect();
            let mut args: Vec<String> = screen
                .params
                .iter()
                .map(|p| {
                    let ident = swift_ident(&p.name);
                    format!("{ident}: {ident}")
                })
                .collect();
            if let Some(active_arg) = active_arg {
                args.push(active_arg.to_string());
            }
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum FlexAxis {
    Horizontal,
    Vertical,
}

#[derive(Clone, Copy)]
struct EmitCtx<'a> {
    app: &'a App,
    screen: Option<&'a Screen>,
    auto_await: bool,
    shared_store_prefix: Option<&'static str>,
    current_view_id_expr: Option<&'a str>,
    loop_entries: &'a [String],
    ancestor_scroll_v: bool,
    ancestor_scroll_h: bool,
    parent_flex_axis: Option<FlexAxis>,
    in_pure_fn: bool,
    local_names: &'a [&'a str],
}

fn collect_screen_overlays<'a>(
    node: &'a ViewNode,
    sheets: &mut Vec<&'a ViewNode>,
    dialogs: &mut Vec<&'a ViewNode>,
) {
    match node.kind {
        ViewKind::Sheet => {
            sheets.push(node);
            return;
        }
        ViewKind::Dialog => {
            dialogs.push(node);
            return;
        }
        _ => {}
    }
    for child in &node.children {
        collect_screen_overlays(child, sheets, dialogs);
    }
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
    for d in &app.derived {
        state_types.insert(d.name.as_str(), d.ty.clone());
    }
    for param in &screen.params {
        state_types.insert(param.name.as_str(), param.ty.clone());
    }
    for st in &screen.states {
        state_types.insert(st.name.as_str(), st.ty.clone());
    }
    for d in &screen.derived {
        state_types.insert(d.name.as_str(), d.ty.clone());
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
        current_view_id_expr: None,
        loop_entries: &[],
        ancestor_scroll_v: false,
        ancestor_scroll_h: false,
        parent_flex_axis: None,
        in_pure_fn: false,
        local_names: &[],
    };

    let mut out = String::new();
    out.push_str("import SwiftUI\n\n");
    let _ = writeln!(out, "public struct {view_name}: View {{");
    let uses_animation_triggers = screen.actions.iter().any(|a| a.body.contains_animate())
        || refinel_core::view_has_animation_trigger(&screen.view);
    let uses_viewport = screen_uses_viewport(screen);
    let actions_use_viewport = screen_actions_or_ticks_use_viewport(screen);
    let interaction_targets = refinel_core::collect_view_interaction_targets(&screen.view);
    let has_lifecycle_hooks = screen_has_lifecycle_hooks(screen);

    if use_app_store {
        out.push_str("    @ObservedObject private var refinelStore: RefinelAppStore\n");
        if has_lifecycle_hooks {
            out.push_str("    private let isActive: Bool\n");
        }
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
    if !interaction_targets.hovered.is_empty() {
        out.push_str("    @State private var __refinelHovered: Set<String> = []\n");
    }
    if !interaction_targets.pressed.is_empty() {
        out.push_str("    @State private var __refinelPressed: Set<String> = []\n");
    }
    if !interaction_targets.focused.is_empty() {
        out.push_str("    @FocusState private var __refinelFocused: String?\n");
    }

    if use_app_store && !app.states.is_empty() {
        let mut wrote_header = false;
        for st in &app.states {
            if screen.states.iter().any(|s| s.name == st.name)
                || screen.derived.iter().any(|d| d.name == st.name)
                || screen.params.iter().any(|p| p.name == st.name)
            {
                continue;
            }
            if !wrote_header {
                out.push('\n');
                wrote_header = true;
            }
            let ident = swift_ident(&st.name);
            let ty = swift_type(&st.ty);
            let _ = writeln!(out, "    private var {ident}: {ty} {{");
            let _ = writeln!(out, "        get {{ refinelStore.{ident} }}");
            let _ = writeln!(out, "        nonmutating set {{ refinelStore.{ident} = newValue }}");
            out.push_str("    }\n");
        }
    }

    if !screen.derived.is_empty() {
        let order = topo_sort_deriveds(&screen.derived).map_err(|cycle| {
            CompileError::Internal(format!(
                "cyclic screen derived state: {}",
                cycle.join(" -> ")
            ))
        })?;
        for idx in order {
            let d = &screen.derived[idx];
            let ident = swift_ident(&d.name);
            let ty = swift_type(&d.ty);
            let expr_code = emit_expr_coerced(&d.expr, &state_types, Some(&d.ty), &pure_ctx)?;
            out.push('\n');
            let _ = writeln!(out, "    private var {ident}: {ty} {{");
            let _ = writeln!(out, "        {expr_code}");
            out.push_str("    }\n");
        }
    }

    if use_app_store
        || !screen.states.is_empty()
        || !screen.derived.is_empty()
        || uses_animation_triggers
        || !interaction_targets.is_empty()
    {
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
        if has_lifecycle_hooks {
            init_params.push("isActive: Bool = true".to_string());
        }
        let _ = writeln!(out, "    public init({}) {{", init_params.join(", "));
        out.push_str("        self._refinelStore = ObservedObject(wrappedValue: store)\n");
        if has_lifecycle_hooks {
            out.push_str("        self.isActive = isActive\n");
        }
        for param in &screen.params {
            let ident = swift_ident(&param.name);
            let _ = writeln!(out, "        self.{ident} = {ident}");
        }
        let mut init_env: HashMap<&str, ValueType> = HashMap::new();
        for st in &app.states {
            init_env.insert(st.name.as_str(), st.ty.clone());
        }
        for d in &app.derived {
            init_env.insert(d.name.as_str(), d.ty.clone());
        }
        for param in &screen.params {
            init_env.insert(param.name.as_str(), param.ty.clone());
        }
        let init_ctx = EmitCtx {
            app,
            screen: Some(screen),
            auto_await: false,
            shared_store_prefix: Some("store."),
            current_view_id_expr: None,
            loop_entries: &[],
            ancestor_scroll_v: false,
            ancestor_scroll_h: false,
            parent_flex_axis: None,
            in_pure_fn: false,
            local_names: &[],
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

    let mut hoisted_sheets = Vec::new();
    let mut hoisted_dialogs = Vec::new();
    collect_screen_overlays(&screen.view, &mut hoisted_sheets, &mut hoisted_dialogs);

    out.push_str("    public var body: some View {\n");
    let mut loop_counter = 0usize;
    let has_change_hooks = !screen.on_change.is_empty();
    let has_overlays = !hoisted_sheets.is_empty() || !hoisted_dialogs.is_empty();
    if uses_viewport {
        out.push_str("        GeometryReader { refinelViewportProxy in\n");
        out.push_str(
            "            let refinelViewportWidth = Double(refinelViewportProxy.size.width)\n",
        );
        out.push_str(
            "            let refinelViewportHeight = Double(refinelViewportProxy.size.height)\n",
        );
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
        for sheet_node in &hoisted_sheets {
            emit_swift_sheet_modifier(
                &mut out,
                &pure_ctx,
                sheet_node,
                &hoisted_dialogs,
                &state_types,
                &actions_map,
                3,
                &mut loop_counter,
            )?;
        }
        if !hoisted_dialogs.is_empty() {
            let root_guard = swift_no_sheet_open_guard(&pure_ctx, &hoisted_sheets)?;
            emit_swift_dialog_overlay(
                &mut out,
                &pure_ctx,
                &hoisted_dialogs,
                root_guard.as_deref(),
                &state_types,
                &actions_map,
                3,
                &mut loop_counter,
            )?;
        }
        out.push_str("        }\n");
    } else {
        let needs_lifecycle_group = (has_lifecycle_hooks || has_change_hooks || has_overlays)
            && matches!(screen.view.kind, ViewKind::If | ViewKind::For);
        if needs_lifecycle_group {
            out.push_str("        Group {\n");
        }
        emit_view_node(
            &mut out,
            &pure_ctx,
            &screen.view,
            &state_types,
            &actions_map,
            if needs_lifecycle_group { 3 } else { 2 },
            true,
            &mut loop_counter,
            &[],
        )?;
        if needs_lifecycle_group {
            out.push_str("        }\n");
        }
    }
    if has_lifecycle_hooks {
        emit_swift_lifecycle_modifiers(
            &mut out,
            screen,
            use_app_store,
            &actions_map,
            &state_types,
            &pure_ctx,
        )?;
    }
    if has_change_hooks {
        emit_swift_change_modifiers(
            &mut out,
            &screen.on_change,
            &actions_map,
            &state_types,
            &pure_ctx,
        )?;
    }
    if !uses_viewport {
        emit_ignores_safe_area_modifier(&mut out, &screen.view, "        ");
        for sheet_node in &hoisted_sheets {
            emit_swift_sheet_modifier(
                &mut out,
                &pure_ctx,
                sheet_node,
                &hoisted_dialogs,
                &state_types,
                &actions_map,
                2,
                &mut loop_counter,
            )?;
        }
        if !hoisted_dialogs.is_empty() {
            let root_guard = swift_no_sheet_open_guard(&pure_ctx, &hoisted_sheets)?;
            emit_swift_dialog_overlay(
                &mut out,
                &pure_ctx,
                &hoisted_dialogs,
                root_guard.as_deref(),
                &state_types,
                &actions_map,
                2,
                &mut loop_counter,
            )?;
        }
    } else {
        emit_ignores_safe_area_modifier(&mut out, &screen.view, "        ");
    }
    out.push_str("    }\n");

    let pure_fn_ctx = EmitCtx {
        in_pure_fn: true,
        ..pure_ctx
    };
    for f in &screen.functions {
        out.push('\n');
        emit_pure_fn(&mut out, f, &pure_fn_ctx, "private static ", 1)?;
    }

    let action_ctx = EmitCtx {
        app,
        screen: Some(screen),
        auto_await: true,
        shared_store_prefix: None,
        current_view_id_expr: None,
        loop_entries: &[],
        ancestor_scroll_v: false,
        ancestor_scroll_h: false,
        parent_flex_axis: None,
        in_pure_fn: false,
        local_names: &[],
    };
    for action in &screen.actions {
        out.push('\n');
        emit_action_method(&mut out, action, &state_types, &action_ctx)?;
    }

    out.push_str("}\n");
    Ok(out)
}

fn emit_swift_hook_calls(
    out: &mut String,
    hooks: &[ScreenHookDecl],
    actions: &HashMap<&str, &ActionDecl>,
    env: &HashMap<&str, ValueType>,
    ctx: &EmitCtx<'_>,
    indent: usize,
) -> Result<(), CompileError> {
    let pad = "    ".repeat(indent);
    let mut calls: Vec<(String, bool)> = Vec::with_capacity(hooks.len());
    let mut any_async = false;
    for hook in hooks {
        let action_decl = actions.get(hook.action.as_str()).copied();
        let is_async =
            action_decl.is_some_and(|a| a.is_async() || stmt_contains_async_capability(&a.body));
        any_async |= is_async;
        let method = swift_action_call_target(ctx.app, ctx.screen, &hook.action);
        let mut call_args = Vec::with_capacity(hook.args.len());
        for (idx, arg) in hook.args.iter().enumerate() {
            let expected = action_decl
                .and_then(|a| a.params.get(idx))
                .and_then(|p| p.ty.as_ref());
            call_args.push(emit_expr_coerced(arg, env, expected, ctx)?);
        }
        calls.push((format!("{method}({})", call_args.join(", ")), is_async));
    }
    if any_async {
        let task_ctor = if swift_shadows_concurrency_task(ctx.app) {
            "_Concurrency.Task"
        } else {
            "Task"
        };
        let _ = writeln!(out, "{pad}{task_ctor} {{");
        for (call, is_async) in calls {
            if is_async {
                let _ = writeln!(out, "{pad}    await {call}");
            } else {
                let _ = writeln!(out, "{pad}    {call}");
            }
        }
        let _ = writeln!(out, "{pad}}}");
    } else {
        for (call, _) in calls {
            let _ = writeln!(out, "{pad}{call}");
        }
    }
    Ok(())
}

fn emit_swift_lifecycle_modifiers(
    out: &mut String,
    screen: &Screen,
    use_app_store: bool,
    actions: &HashMap<&str, &ActionDecl>,
    state_types: &HashMap<&str, ValueType>,
    ctx: &EmitCtx<'_>,
) -> Result<(), CompileError> {
    let has_appear = !screen.on_appear.is_empty();
    let has_disappear = !screen.on_disappear.is_empty();
    if !use_app_store {
        if has_appear {
            out.push_str("        .onAppear {\n");
            emit_swift_hook_calls(out, &screen.on_appear, actions, state_types, ctx, 3)?;
            out.push_str("        }\n");
        }
        if has_disappear {
            out.push_str("        .onDisappear {\n");
            emit_swift_hook_calls(out, &screen.on_disappear, actions, state_types, ctx, 3)?;
            out.push_str("        }\n");
        }
        return Ok(());
    }

    if has_appear {
        out.push_str("        .onAppear {\n");
        out.push_str("            if isActive {\n");
        emit_swift_hook_calls(out, &screen.on_appear, actions, state_types, ctx, 4)?;
        out.push_str("            }\n");
        out.push_str("        }\n");
    }
    out.push_str("        .onChange(of: isActive) { _, active in\n");
    if has_appear && has_disappear {
        out.push_str("            if active {\n");
        emit_swift_hook_calls(out, &screen.on_appear, actions, state_types, ctx, 4)?;
        out.push_str("            } else {\n");
        emit_swift_hook_calls(out, &screen.on_disappear, actions, state_types, ctx, 4)?;
        out.push_str("            }\n");
    } else if has_appear {
        out.push_str("            if active {\n");
        emit_swift_hook_calls(out, &screen.on_appear, actions, state_types, ctx, 4)?;
        out.push_str("            }\n");
    } else if has_disappear {
        out.push_str("            if !active {\n");
        emit_swift_hook_calls(out, &screen.on_disappear, actions, state_types, ctx, 4)?;
        out.push_str("            }\n");
    }
    out.push_str("        }\n");
    if has_disappear {
        out.push_str("        .onDisappear {\n");
        out.push_str("            if isActive {\n");
        emit_swift_hook_calls(out, &screen.on_disappear, actions, state_types, ctx, 4)?;
        out.push_str("            }\n");
        out.push_str("        }\n");
    }
    Ok(())
}

fn emit_swift_single_action_call(
    out: &mut String,
    action_name: &str,
    args: &[Expr],
    actions: &HashMap<&str, &ActionDecl>,
    env: &HashMap<&str, ValueType>,
    ctx: &EmitCtx<'_>,
    indent: usize,
) -> Result<(), CompileError> {
    let pad = "    ".repeat(indent);
    let action_decl = actions.get(action_name).copied();
    let is_async =
        action_decl.is_some_and(|a| a.is_async() || stmt_contains_async_capability(&a.body));
    let method = swift_action_call_target(ctx.app, ctx.screen, action_name);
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
        let _ = writeln!(out, "{pad}{task_ctor} {{");
        let _ = writeln!(out, "{pad}    await {call}");
        let _ = writeln!(out, "{pad}}}");
    } else {
        let _ = writeln!(out, "{pad}{call}");
    }
    Ok(())
}

fn emit_swift_change_modifiers(
    out: &mut String,
    hooks: &[ScreenChangeHookDecl],
    actions: &HashMap<&str, &ActionDecl>,
    state_types: &HashMap<&str, ValueType>,
    ctx: &EmitCtx<'_>,
) -> Result<(), CompileError> {
    for hook in hooks {
        let watch_code = emit_expr(&hook.watch, state_types, None, true, ctx)?;
        let _ = writeln!(out, "        .onChange(of: {watch_code}) {{ _, _ in");
        emit_swift_single_action_call(out, &hook.action, &hook.args, actions, state_types, ctx, 3)?;
        out.push_str("        }\n");
    }
    Ok(())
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
    let mut local_names: Vec<&str> = ctx.local_names.to_vec();
    let mut params_swift = Vec::with_capacity(action.params.len());
    for param in &action.params {
        let p_ident = swift_ident(&param.name);
        let p_ty = param.ty.clone().unwrap_or(ValueType::String);
        env.insert(param.name.as_str(), p_ty.clone());
        local_names.push(param.name.as_str());
        params_swift.push(format!("_ {p_ident}: {}", swift_type(&p_ty)));
    }
    let body_ctx = EmitCtx {
        local_names: &local_names,
        ..*ctx
    };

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
    emit_stmt(out, &action.body, state_types, &env, &body_ctx, 2)?;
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
            let mut local_names: Vec<&str> = ctx.local_names.to_vec();
            let _ = writeln!(out, "{pad}do {{");
            for b in bindings {
                let b_ident = swift_ident(&b.name);
                let cur_ctx = EmitCtx {
                    local_names: &local_names,
                    ..*ctx
                };
                let inferred = infer_expr_type(ctx.app, ctx.screen, &b.value, &local_env, None);
                let val_code = emit_expr(&b.value, &local_env, inferred.as_ref(), true, &cur_ctx)?;
                let _ = writeln!(out, "{pad}    let {b_ident} = {val_code}");
                if let Some(ty) = inferred {
                    local_env.insert(b.name.as_str(), ty);
                }
                local_names.push(b.name.as_str());
            }
            let body_ctx = EmitCtx {
                local_names: &local_names,
                ..*ctx
            };
            emit_stmt(out, body, state_types, &local_env, &body_ctx, indent + 1)?;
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
                let mut arm_locals: Vec<&str> = ctx.local_names.to_vec();
                let case_pat =
                    emit_swift_pattern(&arm.pattern, scrut_ty.as_ref(), &mut arm_env, ctx.app);
                let _ = writeln!(out, "{pad}{case_pat}");
                if let Some(bound_name) = swift_pattern_binding_name(&arm.pattern) {
                    let _ = writeln!(out, "{pad}    _ = {}", swift_ident(bound_name));
                    arm_locals.push(bound_name);
                }
                let arm_ctx = EmitCtx {
                    local_names: &arm_locals,
                    ..*ctx
                };
                emit_stmt(out, &arm.body, state_types, &arm_env, &arm_ctx, indent + 1)?;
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
            let mut args = format!(
                "atPercent: {}, opacity: {}, x: {}, y: {}",
                format_decimal(kf.at_percent, 3),
                format_decimal(kf.opacity, 4),
                format_decimal(kf.x, 3),
                format_decimal(kf.y, 3),
            );
            if (kf.scale - 1.0).abs() > 1e-4 {
                let _ = write!(args, ", scale: {}", format_decimal(kf.scale, 4));
            }
            if kf.rotate.abs() > 1e-4 {
                let _ = write!(args, ", rotation: {}", format_decimal(kf.rotate, 3));
            }
            format!("RefinelKeyframe({args})")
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
    let node_ctx = EmitCtx {
        current_view_id_expr: Some(&view_id_expr),
        loop_entries,
        ..*ctx
    };
    let ctx = &node_ctx;
    let interaction_targets = ctx
        .screen
        .map(|screen| refinel_core::collect_view_interaction_targets(&screen.view))
        .unwrap_or_default();
    let tracks_hover = interaction_targets.hovered.contains(node_id);
    let tracks_press = interaction_targets.pressed.contains(node_id);
    let tracks_focus = interaction_targets.focused.contains(node_id);
    let replay_animations = ctx.screen.is_some_and(|screen| {
        screen.actions.iter().any(|a| a.body.contains_animate())
            || refinel_core::view_has_animation_trigger(&screen.view)
    });
    let anim_suffix = swift_animation_modifier(node, replay_animations);
    let emit_anim = |out: &mut String, pad: &str| -> Result<(), CompileError> {
        emit_visual_effects_modifiers(out, ctx, node, env, pad)?;
        emit_swift_state_transition_animations(out, ctx, node, env, pad)?;
        if tracks_focus {
            if matches!(
                node.kind,
                ViewKind::TextField | ViewKind::TextArea | ViewKind::PasswordField
            ) {
                let _ = writeln!(out, "{pad}.focused($__refinelFocused, equals: {view_id_expr})");
            } else {
                let _ = writeln!(out, "{pad}.focusable()");
                let _ = writeln!(out, "{pad}.focused($__refinelFocused, equals: {view_id_expr})");
            }
        }
        if tracks_hover {
            let _ = writeln!(
                out,
                "{pad}.onHover {{ hovering in if hovering {{ __refinelHovered.insert({view_id_expr}) }} else {{ __refinelHovered.remove({view_id_expr}) }} }}"
            );
        }
        if tracks_press {
            let _ = writeln!(
                out,
                "{pad}.simultaneousGesture(DragGesture(minimumDistance: 0).onChanged {{ _ in __refinelPressed.insert({view_id_expr}) }}.onEnded {{ _ in __refinelPressed.remove({view_id_expr}) }})"
            );
        }
        if !anim_suffix.is_empty() {
            let _ = writeln!(out, "{pad}{anim_suffix}");
        }
        emit_flex_layout_value(out, ctx, node, env, pad)?;
        Ok(())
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
            let body_children: Vec<&ViewNode> = node
                .children
                .iter()
                .filter(|c| !matches!(c.kind, ViewKind::Alert | ViewKind::Sheet | ViewKind::Dialog))
                .collect();
            let alert_children: Vec<&ViewNode> = node
                .children
                .iter()
                .filter(|c| c.kind == ViewKind::Alert)
                .collect();
            let has_child_transition = body_children.iter().any(|c| if_transition_spec(c).is_some());
            let use_lazy = scroll == ScrollAxis::Vertical
                && !ctx.ancestor_scroll_v
                && !swift_container_wrap(node)
                && !has_child_transition
                && body_children.iter().any(|c| c.kind == ViewKind::For);
            let use_flex = !use_lazy
                && !swift_container_wrap(node)
                && body_children.iter().any(|c| node_or_control_flow_has_flex(c));
            let child_ctx = EmitCtx {
                ancestor_scroll_v: ctx.ancestor_scroll_v
                    || matches!(scroll, ScrollAxis::Vertical | ScrollAxis::Both),
                ancestor_scroll_h: ctx.ancestor_scroll_h
                    || matches!(scroll, ScrollAxis::Horizontal | ScrollAxis::Both),
                parent_flex_axis: if use_flex {
                    Some(FlexAxis::Vertical)
                } else {
                    None
                },
                ..*ctx
            };
            let stack_indent = if scroll != ScrollAxis::None {
                let axes = swift_scroll_axes(scroll);
                let _ = writeln!(out, "{pad}ScrollView({axes}) {{");
                indent + 1
            } else {
                indent
            };
            let stack_pad = "    ".repeat(stack_indent);
            if use_flex {
                let cross_align = swift_alignment(anchor);
                let _ = writeln!(
                    out,
                    "{stack_pad}RefinelFlexStackLayout(isHorizontal: false, spacing: {spacing}, crossAlignment: {cross_align}) {{"
                );
            } else {
                let stack_ctor = if use_lazy { "LazyVStack" } else { "VStack" };
                let _ = writeln!(
                    out,
                    "{stack_pad}{stack_ctor}(alignment: {align}, spacing: {spacing}) {{"
                );
            }
            emit_swift_stack_children(
                out,
                &child_ctx,
                &body_children,
                if use_flex { None } else { justify },
                env,
                actions,
                stack_indent + 1,
                loop_counter,
                loop_entries,
            )?;
            let _ = writeln!(out, "{stack_pad}}}");
            if scroll != ScrollAxis::None {
                let _ = writeln!(out, "{pad}}}");
                emit_swift_on_refresh_modifier(out, ctx, node, env, actions, &pad, indent)?;
            }
            emit_swift_child_transition_animations(out, &child_ctx, &body_children, env, &pad)?;
            emit_container_modifiers(out, ctx, node, env, actions, node_id, &pad, indent, is_root)?;
            let _ = writeln!(out, "{pad}.id({view_id_expr})");
            emit_anim(out, &pad)?;
            for alert_node in alert_children {
                emit_swift_alert_modifier(out, ctx, alert_node, env, actions, &pad, indent)?;
            }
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
            let body_children: Vec<&ViewNode> = node
                .children
                .iter()
                .filter(|c| !matches!(c.kind, ViewKind::Alert | ViewKind::Sheet | ViewKind::Dialog))
                .collect();
            let alert_children: Vec<&ViewNode> = node
                .children
                .iter()
                .filter(|c| c.kind == ViewKind::Alert)
                .collect();
            let has_child_transition = body_children.iter().any(|c| if_transition_spec(c).is_some());
            let use_lazy = scroll == ScrollAxis::Horizontal
                && !ctx.ancestor_scroll_h
                && !wrap
                && !has_child_transition
                && body_children.iter().any(|c| c.kind == ViewKind::For);
            let use_flex = !use_lazy
                && !wrap
                && body_children.iter().any(|c| node_or_control_flow_has_flex(c));
            let child_ctx = EmitCtx {
                ancestor_scroll_v: ctx.ancestor_scroll_v
                    || matches!(scroll, ScrollAxis::Vertical | ScrollAxis::Both),
                ancestor_scroll_h: ctx.ancestor_scroll_h
                    || matches!(scroll, ScrollAxis::Horizontal | ScrollAxis::Both),
                parent_flex_axis: if use_flex {
                    Some(FlexAxis::Horizontal)
                } else {
                    None
                },
                ..*ctx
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
            } else if use_flex {
                let cross_align = swift_alignment(anchor);
                let _ = writeln!(
                    out,
                    "{stack_pad}RefinelFlexStackLayout(isHorizontal: true, spacing: {spacing}, crossAlignment: {cross_align}) {{"
                );
            } else {
                let stack_ctor = if use_lazy { "LazyHStack" } else { "HStack" };
                let _ = writeln!(
                    out,
                    "{stack_pad}{stack_ctor}(alignment: {align}, spacing: {spacing}) {{"
                );
            }
            emit_swift_stack_children(
                out,
                &child_ctx,
                &body_children,
                if wrap || use_flex { None } else { justify },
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
            emit_swift_child_transition_animations(out, &child_ctx, &body_children, env, &pad)?;
            emit_container_modifiers(out, ctx, node, env, actions, node_id, &pad, indent, is_root)?;
            let _ = writeln!(out, "{pad}.id({view_id_expr})");
            emit_anim(out, &pad)?;
            for alert_node in alert_children {
                emit_swift_alert_modifier(out, ctx, alert_node, env, actions, &pad, indent)?;
            }
        }
        ViewKind::Box | ViewKind::ZStack => {
            let align = swift_alignment(AlignAnchor::from_keyword_for_kind(
                node.kind,
                prop_keyword(node, "align"),
            ));
            let scroll = ScrollAxis::from_node(node);
            let body_children: Vec<&ViewNode> = node
                .children
                .iter()
                .filter(|c| !matches!(c.kind, ViewKind::Alert | ViewKind::Sheet | ViewKind::Dialog))
                .collect();
            let alert_children: Vec<&ViewNode> = node
                .children
                .iter()
                .filter(|c| c.kind == ViewKind::Alert)
                .collect();
            let child_ctx = EmitCtx {
                ancestor_scroll_v: ctx.ancestor_scroll_v
                    || matches!(scroll, ScrollAxis::Vertical | ScrollAxis::Both),
                ancestor_scroll_h: ctx.ancestor_scroll_h
                    || matches!(scroll, ScrollAxis::Horizontal | ScrollAxis::Both),
                parent_flex_axis: None,
                ..*ctx
            };
            let stack_indent = if scroll != ScrollAxis::None {
                let axes = swift_scroll_axes(scroll);
                let _ = writeln!(out, "{pad}ScrollView({axes}) {{");
                indent + 1
            } else {
                indent
            };
            let stack_pad = "    ".repeat(stack_indent);
            let _ = writeln!(out, "{stack_pad}ZStack(alignment: {align}) {{");
            if body_children.is_empty() {
                let _ = writeln!(out, "{stack_pad}    EmptyView()");
            } else {
                for child in &body_children {
                    emit_view_node(
                        out,
                        &child_ctx,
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
                emit_swift_on_refresh_modifier(out, ctx, node, env, actions, &pad, indent)?;
            }
            emit_swift_child_transition_animations(out, &child_ctx, &body_children, env, &pad)?;
            emit_container_modifiers(out, ctx, node, env, actions, node_id, &pad, indent, is_root)?;
            let _ = writeln!(out, "{pad}.id({view_id_expr})");
            emit_anim(out, &pad)?;
            for alert_node in alert_children {
                emit_swift_alert_modifier(out, ctx, alert_node, env, actions, &pad, indent)?;
            }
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
            let body_children: Vec<&ViewNode> = node
                .children
                .iter()
                .filter(|c| !matches!(c.kind, ViewKind::Alert | ViewKind::Sheet | ViewKind::Dialog))
                .collect();
            let alert_children: Vec<&ViewNode> = node
                .children
                .iter()
                .filter(|c| c.kind == ViewKind::Alert)
                .collect();
            let child_ctx = EmitCtx {
                ancestor_scroll_v: ctx.ancestor_scroll_v
                    || matches!(scroll, ScrollAxis::Vertical | ScrollAxis::Both),
                ancestor_scroll_h: ctx.ancestor_scroll_h
                    || matches!(scroll, ScrollAxis::Horizontal | ScrollAxis::Both),
                parent_flex_axis: None,
                ..*ctx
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
                "{stack_pad}LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: {col_gap}, alignment: {align}), count: {cols_expr}), alignment: {h_align}, spacing: {row_gap}) {{"
            );
            if body_children.is_empty() {
                let _ = writeln!(out, "{stack_pad}    EmptyView()");
            } else {
                for child in &body_children {
                    emit_view_node(
                        out,
                        &child_ctx,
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
                emit_swift_on_refresh_modifier(out, ctx, node, env, actions, &pad, indent)?;
            }
            emit_swift_child_transition_animations(out, &child_ctx, &body_children, env, &pad)?;
            emit_container_modifiers(out, ctx, node, env, actions, node_id, &pad, indent, is_root)?;
            let _ = writeln!(out, "{pad}.id({view_id_expr})");
            emit_anim(out, &pad)?;
            for alert_node in alert_children {
                emit_swift_alert_modifier(out, ctx, alert_node, env, actions, &pad, indent)?;
            }
        }
        ViewKind::Text => {
            let has_spans = !node.children.is_empty();
            let val_prop = node.prop("value");
            if val_prop.is_none() && !has_spans {
                return Err(CompileError::Internal(
                    "text node missing :value or span children".to_string(),
                ));
            }
            let size = emit_stateful_dimension_prop(ctx, node, "size", env, "16")?;
            let font_expr = emit_font_expr(node, &size, "regular");
            let fg = emit_stateful_color_prop(ctx, node, "color", env, ".primary")?;

            if has_spans {
                let attr_expr = emit_swift_rich_text_expr(ctx, node, env, &size, &fg)?;
                if let Some(icon_name) = prop_icon(node) {
                    let icon_expr = swift_icon_expr_with_color(icon_name, &size, &fg);
                    let _ = writeln!(out, "{pad}HStack(spacing: 6) {{");
                    let _ = writeln!(out, "{pad}    {icon_expr}");
                    let _ = writeln!(out, "{pad}    Text({attr_expr})");
                    let _ = writeln!(out, "{pad}}}");
                } else {
                    let _ = writeln!(out, "{pad}Text({attr_expr})");
                }
            } else {
                let val_prop = val_prop.unwrap();
                let raw_text_expr = emit_stateful_string_prop(ctx, node, "value", env, "\"\"")?;
                let text_expr = apply_swift_text_transform(ctx, node, env, raw_text_expr)?;
                if let Some(icon_name) = prop_icon(node) {
                    let icon_expr = swift_icon_expr_with_color(icon_name, &size, &fg);
                    match &val_prop.value {
                        PropValue::Literal(LiteralValue::Str(s))
                            if s.is_empty() && node.states.is_empty() =>
                        {
                            let _ = writeln!(out, "{pad}{icon_expr}");
                        }
                        PropValue::Literal(_) if node.states.is_empty() => {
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
            }
            let _ = writeln!(out, "{pad}    .font({font_expr})");
            let _ = writeln!(out, "{pad}    .foregroundStyle({fg})");
            emit_swift_typography_modifiers(out, ctx, node, env, &format!("{pad}    "), &size)?;

            if let Some(align_kw) = prop_keyword(node, "align") {
                let text_align = match align_kw {
                    "leading" | "left" => ".leading",
                    "trailing" | "right" => ".trailing",
                    _ => ".center",
                };
                let _ = writeln!(out, "{pad}    .multilineTextAlignment({text_align})");
            }
            let has_max_lines = node_has_prop_or_state(node, "max-lines");
            if has_max_lines {
                let max_lines_expr = emit_stateful_int_prop(ctx, node, "max-lines", env, "1")?;
                let _ = writeln!(out, "{pad}    .lineLimit(Swift.max(1, Int({max_lines_expr})))");
                let _ = writeln!(out, "{pad}    .truncationMode(.tail)");
            } else {
                match TextWrap::from_node(node) {
                    TextWrap::Wrap => {}
                    TextWrap::NoWrap => {
                        let _ = writeln!(out, "{pad}    .lineLimit(1)");
                        let _ = writeln!(
                            out,
                            "{pad}    .fixedSize(horizontal: true, vertical: false)"
                        );
                    }
                    TextWrap::Ellipsis => {
                        let _ = writeln!(out, "{pad}    .lineLimit(1)");
                        let _ = writeln!(out, "{pad}    .truncationMode(.tail)");
                    }
                }
            }
            emit_swift_padding_modifiers(out, ctx, node, env, &format!("{pad}    "), None)?;
            emit_frame_modifier(out, ctx, node, env, &format!("{pad}    "), is_root)?;
            emit_background_modifiers(out, ctx, node, env, &format!("{pad}    "))?;
            emit_clip_shape_modifier(out, ctx, node, env, &format!("{pad}    "), false, "0")?;
            emit_shadow_modifier(out, ctx, node, env, &format!("{pad}    "), "0")?;
            emit_border_overlay(out, ctx, node, env, &format!("{pad}    "), "0")?;
            emit_swift_gesture_modifiers(
                out,
                ctx,
                node,
                env,
                actions,
                node_id,
                &format!("{pad}    "),
                indent + 1,
                true,
            )?;
            emit_swift_margin_modifiers(out, ctx, node, env, &format!("{pad}    "))?;
            let _ = writeln!(out, "{pad}    .id({view_id_expr})");
            emit_anim(out, &format!("{pad}    "))?;
        }
        ViewKind::Span => {
            let _ = writeln!(out, "{pad}EmptyView()");
        }
        ViewKind::Button => {
            let has_children = !node.children.is_empty();
            let label_prop = node.prop("label");
            let label_expr = match label_prop {
                Some(lp) => apply_swift_text_transform(
                    ctx,
                    node,
                    env,
                    emit_string_prop(ctx, &lp.value, env)?,
                )?,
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
            let fg = emit_stateful_color_prop(ctx, node, "color", env, ".primary")?;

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
                let btn_child_ctx = EmitCtx {
                    parent_flex_axis: None,
                    ..*ctx
                };
                let _ = writeln!(out, "{inner_pad}HStack(spacing: 0) {{");
                for child in &node.children {
                    emit_view_node(
                        out,
                        &btn_child_ctx,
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
                let icon_expr = swift_icon_expr_with_color(icon_name, &size, &fg);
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
                emit_swift_typography_modifiers(out, ctx, node, env, &mod_pad, &size)?;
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
            emit_background_modifiers(out, ctx, node, env, &mod_pad)?;
            emit_clip_shape_modifier(out, ctx, node, env, &mod_pad, true, "0")?;
            emit_shadow_modifier(out, ctx, node, env, &mod_pad, "0")?;
            emit_border_overlay(out, ctx, node, env, &mod_pad, "0")?;
            emit_swift_margin_modifiers(out, ctx, node, env, &mod_pad)?;
            let _ = writeln!(out, "{pad}}}");
            let _ = writeln!(out, "{pad}.buttonStyle(.plain)");
            emit_swift_disabled_modifier(out, ctx, node, env, &pad)?;
            let _ = writeln!(out, "{pad}.id({view_id_expr})");
            emit_anim(out, &pad)?;
        }
        ViewKind::TextField => {
            let placeholder_expr = match node.prop("placeholder") {
                Some(p) => emit_string_prop(ctx, &p.value, env)?,
                None => "\"\"".to_string(),
            };
            let bind_prop = node.prop("bind").ok_or_else(|| {
                CompileError::Internal("text-field node missing :bind".to_string())
            })?;
            let (_raw, state_ref, binding_expr) =
                emit_swift_state_bind(ctx, bind_prop, "text-field")?;
            let size = match node.prop("size") {
                Some(p) => emit_dimension_prop(ctx, &p.value, env)?,
                None => "16".to_string(),
            };
            let font_expr = emit_font_expr(node, &size, "regular");
            let fg = emit_stateful_color_prop(ctx, node, "color", env, ".primary")?;
            let mod_pad = format!("{pad}    ");

            let _ = writeln!(
                out,
                "{pad}TextField({placeholder_expr}, text: {binding_expr})"
            );
            let _ = writeln!(out, "{mod_pad}.textFieldStyle(.plain)");
            let _ = writeln!(out, "{mod_pad}.font({font_expr})");
            let _ = writeln!(out, "{mod_pad}.foregroundStyle({fg})");
            emit_swift_typography_modifiers(out, ctx, node, env, &mod_pad, &size)?;

            if let Some(align_kw) = prop_keyword(node, "align") {
                let text_align = match align_kw {
                    "leading" | "left" => ".leading",
                    "trailing" | "right" => ".trailing",
                    _ => ".center",
                };
                let _ = writeln!(out, "{mod_pad}.multilineTextAlignment({text_align})");
            }
            emit_swift_ime_action_modifier(out, node, &mod_pad);
            emit_swift_keyboard_type_modifier(out, node, &mod_pad);
            emit_swift_disabled_modifier(out, ctx, node, env, &mod_pad)?;
            emit_swift_padding_modifiers(
                out,
                ctx,
                node,
                env,
                &mod_pad,
                Some("EdgeInsets(top: 10, leading: 12, bottom: 10, trailing: 12)"),
            )?;
            emit_frame_modifier(out, ctx, node, env, &mod_pad, is_root)?;
            emit_background_modifiers(out, ctx, node, env, &mod_pad)?;
            emit_clip_shape_modifier(out, ctx, node, env, &mod_pad, true, "0")?;
            emit_shadow_modifier(out, ctx, node, env, &mod_pad, "0")?;
            emit_border_overlay(out, ctx, node, env, &mod_pad, "0")?;
            emit_swift_margin_modifiers(out, ctx, node, env, &mod_pad)?;
            emit_swift_submit_modifier(out, ctx, node, node_id, actions, env, &mod_pad, indent + 1)?;
            emit_swift_on_change_modifier(
                out,
                ctx,
                node,
                node_id,
                &state_ref,
                actions,
                env,
                &mod_pad,
                indent + 1,
            )?;
            let _ = writeln!(out, "{mod_pad}.id({view_id_expr})");
            emit_anim(out, &mod_pad)?;
        }
        ViewKind::TextArea => {
            let placeholder_expr = match node.prop("placeholder") {
                Some(p) => emit_string_prop(ctx, &p.value, env)?,
                None => "\"\"".to_string(),
            };
            let bind_prop = node.prop("bind").ok_or_else(|| {
                CompileError::Internal("text-area node missing :bind".to_string())
            })?;
            let (_raw, state_ref, binding_expr) =
                emit_swift_state_bind(ctx, bind_prop, "text-area")?;
            let rows = match node.prop("rows").map(|p| &p.value) {
                Some(PropValue::Literal(LiteralValue::Int(i))) => *i,
                _ => 4,
            };
            let size = match node.prop("size") {
                Some(p) => emit_dimension_prop(ctx, &p.value, env)?,
                None => "15".to_string(),
            };
            let font_expr = emit_font_expr(node, &size, "regular");
            let fg = emit_stateful_color_prop(ctx, node, "color", env, ".primary")?;
            let min_h = rows.max(1) * 22 + 16;
            let mod_pad = format!("{pad}    ");
            let _ = writeln!(out, "{pad}ZStack(alignment: .topLeading) {{");
            let _ = writeln!(out, "{pad}    TextEditor(text: {binding_expr})");
            let _ = writeln!(out, "{pad}        .scrollContentBackground(.hidden)");
            let _ = writeln!(out, "{pad}        .font({font_expr})");
            let _ = writeln!(out, "{pad}        .foregroundStyle({fg})");
            emit_swift_typography_modifiers(out, ctx, node, env, &format!("{pad}        "), &size)?;
            emit_swift_keyboard_type_modifier(out, node, &format!("{pad}        "));
            let _ = writeln!(out, "{pad}        .frame(minHeight: {min_h})");
            let _ = writeln!(out, "{pad}    if {state_ref}.isEmpty {{");
            let _ = writeln!(out, "{pad}        Text({placeholder_expr})");
            let _ = writeln!(out, "{pad}            .font({font_expr})");
            let _ = writeln!(out, "{pad}            .foregroundStyle({fg}.opacity(0.45))");
            let _ = writeln!(out, "{pad}            .padding(.top, 8)");
            let _ = writeln!(out, "{pad}            .padding(.leading, 5)");
            let _ = writeln!(out, "{pad}            .allowsHitTesting(false)");
            let _ = writeln!(out, "{pad}    }}");
            let _ = writeln!(out, "{pad}}}");
            emit_swift_disabled_modifier(out, ctx, node, env, &mod_pad)?;
            emit_swift_padding_modifiers(out, ctx, node, env, &mod_pad, Some("8"))?;
            emit_frame_modifier(out, ctx, node, env, &mod_pad, is_root)?;
            emit_background_modifiers(out, ctx, node, env, &mod_pad)?;
            emit_clip_shape_modifier(out, ctx, node, env, &mod_pad, true, "8")?;
            emit_shadow_modifier(out, ctx, node, env, &mod_pad, "8")?;
            emit_border_overlay(out, ctx, node, env, &mod_pad, "8")?;
            emit_swift_margin_modifiers(out, ctx, node, env, &mod_pad)?;
            emit_swift_on_change_modifier(
                out,
                ctx,
                node,
                node_id,
                &state_ref,
                actions,
                env,
                &mod_pad,
                indent + 1,
            )?;
            let _ = writeln!(out, "{mod_pad}.id({view_id_expr})");
            emit_anim(out, &mod_pad)?;
        }
        ViewKind::PasswordField => {
            let placeholder_expr = match node.prop("placeholder") {
                Some(p) => emit_string_prop(ctx, &p.value, env)?,
                None => "\"\"".to_string(),
            };
            let bind_prop = node.prop("bind").ok_or_else(|| {
                CompileError::Internal("password-field node missing :bind".to_string())
            })?;
            let (_raw, state_ref, binding_expr) =
                emit_swift_state_bind(ctx, bind_prop, "password-field")?;
            let size = match node.prop("size") {
                Some(p) => emit_dimension_prop(ctx, &p.value, env)?,
                None => "16".to_string(),
            };
            let font_expr = emit_font_expr(node, &size, "regular");
            let fg = emit_stateful_color_prop(ctx, node, "color", env, ".primary")?;
            let mod_pad = format!("{pad}    ");
            let _ = writeln!(
                out,
                "{pad}SecureField({placeholder_expr}, text: {binding_expr})"
            );
            let _ = writeln!(out, "{mod_pad}.textFieldStyle(.plain)");
            let _ = writeln!(out, "{mod_pad}.font({font_expr})");
            let _ = writeln!(out, "{mod_pad}.foregroundStyle({fg})");
            emit_swift_typography_modifiers(out, ctx, node, env, &mod_pad, &size)?;
            if let Some(align_kw) = prop_keyword(node, "align") {
                let text_align = match align_kw {
                    "leading" | "left" => ".leading",
                    "trailing" | "right" => ".trailing",
                    _ => ".center",
                };
                let _ = writeln!(out, "{mod_pad}.multilineTextAlignment({text_align})");
            }
            emit_swift_ime_action_modifier(out, node, &mod_pad);
            emit_swift_keyboard_type_modifier(out, node, &mod_pad);
            emit_swift_disabled_modifier(out, ctx, node, env, &mod_pad)?;
            emit_swift_padding_modifiers(
                out,
                ctx,
                node,
                env,
                &mod_pad,
                Some("EdgeInsets(top: 10, leading: 12, bottom: 10, trailing: 12)"),
            )?;
            emit_frame_modifier(out, ctx, node, env, &mod_pad, is_root)?;
            emit_background_modifiers(out, ctx, node, env, &mod_pad)?;
            emit_clip_shape_modifier(out, ctx, node, env, &mod_pad, true, "8")?;
            emit_shadow_modifier(out, ctx, node, env, &mod_pad, "8")?;
            emit_border_overlay(out, ctx, node, env, &mod_pad, "8")?;
            emit_swift_margin_modifiers(out, ctx, node, env, &mod_pad)?;
            emit_swift_submit_modifier(out, ctx, node, node_id, actions, env, &mod_pad, indent + 1)?;
            emit_swift_on_change_modifier(
                out,
                ctx,
                node,
                node_id,
                &state_ref,
                actions,
                env,
                &mod_pad,
                indent + 1,
            )?;
            let _ = writeln!(out, "{mod_pad}.id({view_id_expr})");
            emit_anim(out, &mod_pad)?;
        }
        ViewKind::Image => {
            let dynamic_src = if node.states.iter().any(|s| s.prop("src").is_some())
                || matches!(node.prop("src").map(|p| &p.value), Some(PropValue::Expr { .. }))
            {
                Some(emit_stateful_string_prop(ctx, node, "src", env, "\"\"")?)
            } else {
                None
            };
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
            let fit_enum = match prop_keyword(node, "fit") {
                Some("contain") => ".fit",
                Some("fill") => "nil",
                _ => ".fill",
            };
            let aspect_expr = emit_aspect_ratio_expr(ctx, node, env)?;
            if let Some(ratio) = &aspect_expr {
                let _ = writeln!(out, "{pad}Color.clear");
                let _ = writeln!(out, "{pad}    .aspectRatio({ratio}, contentMode: .fit)");
                let _ = writeln!(out, "{pad}    .overlay(");
                if let Some(src_expr) = &dynamic_src {
                    let _ = writeln!(
                        out,
                        "{pad}        RefinelImageView(src: {src_expr}, fit: {fit_enum})"
                    );
                } else if src_val.starts_with("http://") || src_val.starts_with("https://") {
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
            } else if let Some(src_expr) = &dynamic_src {
                let _ = writeln!(
                    out,
                    "{pad}RefinelImageView(src: {src_expr}, fit: {fit_enum})"
                );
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
            let mod_pad = format!("{pad}    ");
            emit_swift_padding_modifiers(out, ctx, node, env, &mod_pad, None)?;
            emit_frame_modifier_inner(
                out,
                ctx,
                node,
                env,
                &mod_pad,
                is_root,
                aspect_expr.is_some(),
            )?;
            let _ = writeln!(out, "{mod_pad}.clipped()");
            emit_background_modifiers(out, ctx, node, env, &mod_pad)?;
            emit_clip_shape_modifier(out, ctx, node, env, &mod_pad, true, "0")?;
            emit_shadow_modifier(out, ctx, node, env, &mod_pad, "0")?;
            emit_border_overlay(out, ctx, node, env, &mod_pad, "0")?;
            emit_swift_gesture_modifiers(
                out,
                ctx,
                node,
                env,
                actions,
                node_id,
                &mod_pad,
                indent + 1,
                true,
            )?;
            emit_swift_margin_modifiers(out, ctx, node, env, &mod_pad)?;
            if node_has_prop_or_state(node, "alt") && !node_has_prop_or_state(node, "a11y-label") {
                let alt_expr = emit_stateful_string_prop(ctx, node, "alt", env, "\"\"")?;
                let _ = writeln!(out, "{mod_pad}.accessibilityLabel({alt_expr})");
            }
            let _ = writeln!(out, "{mod_pad}.id({view_id_expr})");
            emit_anim(out, &mod_pad)?;
        }
        ViewKind::Toggle => {
            let has_children = !node.children.is_empty();
            let label_expr = match node.prop("label") {
                Some(p) => emit_string_prop(ctx, &p.value, env)?,
                None => "\"\"".to_string(),
            };
            let bind_prop = node.prop("bind").ok_or_else(|| {
                CompileError::Internal("toggle node missing :bind".to_string())
            })?;
            let (_raw, state_ref, binding_expr) =
                emit_swift_state_bind(ctx, bind_prop, "toggle")?;
            let mod_pad = format!("{pad}    ");
            let has_label_style = node.prop("font").is_some()
                || node.prop("weight").is_some()
                || node.prop("size").is_some()
                || node_has_prop_or_state(node, "color");
            if has_children {
                let child_ctx = EmitCtx {
                    parent_flex_axis: None,
                    ..*ctx
                };
                let _ = writeln!(out, "{pad}Toggle(isOn: {binding_expr}) {{");
                emit_swift_inline_children(
                    out,
                    &child_ctx,
                    &node.children,
                    env,
                    actions,
                    indent + 1,
                    loop_counter,
                    loop_entries,
                )?;
                let _ = writeln!(out, "{pad}}}");
            } else if has_label_style {
                let size = match node.prop("size") {
                    Some(p) => emit_dimension_prop(ctx, &p.value, env)?,
                    None => "16".to_string(),
                };
                let font_expr = emit_font_expr(node, &size, "regular");
                let fg = emit_stateful_color_prop(ctx, node, "color", env, ".primary")?;
                let _ = writeln!(out, "{pad}Toggle(isOn: {binding_expr}) {{");
                let _ = writeln!(out, "{pad}    Text({label_expr})");
                let _ = writeln!(out, "{pad}        .font({font_expr})");
                let _ = writeln!(out, "{pad}        .foregroundStyle({fg})");
                let _ = writeln!(out, "{pad}}}");
            } else {
                let _ = writeln!(out, "{pad}Toggle({label_expr}, isOn: {binding_expr})");
            }
            let _ = writeln!(out, "{mod_pad}.toggleStyle(.switch)");
            if node_has_prop_or_state(node, "accent") {
                let accent_val = emit_stateful_color_prop(ctx, node, "accent", env, "Color.accentColor")?;
                let _ = writeln!(out, "{mod_pad}.tint({accent_val})");
            }
            emit_swift_disabled_modifier(out, ctx, node, env, &mod_pad)?;
            emit_swift_padding_modifiers(out, ctx, node, env, &mod_pad, None)?;
            emit_frame_modifier(out, ctx, node, env, &mod_pad, is_root)?;
            emit_background_modifiers(out, ctx, node, env, &mod_pad)?;
            emit_clip_shape_modifier(out, ctx, node, env, &mod_pad, false, "0")?;
            emit_shadow_modifier(out, ctx, node, env, &mod_pad, "0")?;
            emit_border_overlay(out, ctx, node, env, &mod_pad, "0")?;
            emit_swift_margin_modifiers(out, ctx, node, env, &mod_pad)?;
            emit_swift_on_change_modifier(
                out,
                ctx,
                node,
                node_id,
                &state_ref,
                actions,
                env,
                &mod_pad,
                indent + 1,
            )?;
            let _ = writeln!(out, "{mod_pad}.id({view_id_expr})");
            emit_anim(out, &mod_pad)?;
        }
        ViewKind::Checkbox => {
            let has_children = !node.children.is_empty();
            let label_expr = match node.prop("label") {
                Some(p) => emit_string_prop(ctx, &p.value, env)?,
                None => "\"\"".to_string(),
            };
            let bind_prop = node.prop("bind").ok_or_else(|| {
                CompileError::Internal("checkbox node missing :bind".to_string())
            })?;
            let (_raw, state_ref, binding_expr) =
                emit_swift_state_bind(ctx, bind_prop, "checkbox")?;
            let has_accent = node_has_prop_or_state(node, "accent");
            let accent = emit_stateful_color_prop(ctx, node, "accent", env, "Color.accentColor")?;
            let fg = emit_stateful_color_prop(ctx, node, "color", env, ".primary")?;
            let size = match node.prop("size") {
                Some(p) => emit_dimension_prop(ctx, &p.value, env)?,
                None => "16".to_string(),
            };
            let font_expr = emit_font_expr(node, &size, "regular");
            let mod_pad = format!("{pad}    ");
            let child_ctx = EmitCtx {
                parent_flex_axis: None,
                ..*ctx
            };
            let change_targets = ctx
                .screen
                .map(|screen| {
                    refinel_core::collect_animation_trigger_targets(&screen.view, "change", node_id)
                })
                .unwrap_or_default();
            let change_action = node.prop("on-change").and_then(|c| match &c.value {
                PropValue::ActionCall { name, args } => Some((name.as_str(), args.as_slice())),
                _ => None,
            });
            let cb_binding = if change_action.is_some() || !change_targets.is_empty() {
                let mut b = format!(
                    "Binding<Bool>(get: {{ {state_ref} }}, set: {{ __new in\n{pad}    if {state_ref} != __new {{\n{pad}        {state_ref} = __new\n"
                );
                if let Some((name, args)) = change_action {
                    emit_swift_single_action_call(&mut b, name, args, actions, env, ctx, indent + 2)?;
                }
                for target in &change_targets {
                    let _ = writeln!(
                        b,
                        "{pad}        __refinelMotionReplay[{}, default: 0] += 1",
                        swift_string_literal(target)
                    );
                }
                let _ = write!(b, "{pad}    }}\n{pad}}})");
                b
            } else {
                binding_expr
            };
            let group_ctor = if swift_shadows_type(app, "Group") {
                "SwiftUI.Group"
            } else {
                "Group"
            };
            let _ = writeln!(out, "{pad}{group_ctor} {{");
            let _ = writeln!(out, "{pad}    #if os(macOS)");
            let _ = writeln!(out, "{pad}    Toggle(isOn: {cb_binding}) {{");
            if has_children {
                emit_swift_inline_children(
                    out,
                    &child_ctx,
                    &node.children,
                    env,
                    actions,
                    indent + 2,
                    loop_counter,
                    loop_entries,
                )?;
            } else {
                let _ = writeln!(
                    out,
                    "{pad}        Text({label_expr}).font({font_expr}).foregroundStyle({fg})"
                );
            }
            let _ = writeln!(out, "{pad}    }}");
            let _ = writeln!(out, "{pad}    .toggleStyle(.checkbox)");
            if has_accent {
                let _ = writeln!(out, "{pad}    .tint({accent})");
            }
            let _ = writeln!(out, "{pad}    #else");
            let _ = writeln!(out, "{pad}    Button(action: {{");
            let _ = writeln!(out, "{pad}        {state_ref}.toggle()");
            if let Some((name, args)) = change_action {
                emit_swift_single_action_call(out, name, args, actions, env, ctx, indent + 2)?;
            }
            for target in &change_targets {
                let _ = writeln!(
                    out,
                    "{pad}        __refinelMotionReplay[{}, default: 0] += 1",
                    swift_string_literal(target)
                );
            }
            let _ = writeln!(out, "{pad}    }}) {{");
            let _ = writeln!(out, "{pad}        HStack(spacing: 8) {{");
            let _ = writeln!(
                out,
                "{pad}            Image(systemName: {state_ref} ? \"checkmark.square.fill\" : \"square\")"
            );
            let _ = writeln!(
                out,
                "{pad}                .foregroundStyle({state_ref} ? {accent} : Color.secondary)"
            );
            if has_children {
                emit_swift_inline_children(
                    out,
                    &child_ctx,
                    &node.children,
                    env,
                    actions,
                    indent + 3,
                    loop_counter,
                    loop_entries,
                )?;
            } else {
                let _ = writeln!(
                    out,
                    "{pad}            Text({label_expr}).font({font_expr}).foregroundStyle({fg})"
                );
            }
            let _ = writeln!(out, "{pad}        }}");
            let _ = writeln!(out, "{pad}    }}");
            let _ = writeln!(out, "{pad}    .buttonStyle(.plain)");
            let _ = writeln!(
                out,
                "{pad}    .accessibilityAddTraits({state_ref} ? [.isButton, .isSelected] : .isButton)"
            );
            let _ = writeln!(out, "{pad}    #endif");
            let _ = writeln!(out, "{pad}}}");
            emit_swift_disabled_modifier(out, ctx, node, env, &mod_pad)?;
            emit_swift_padding_modifiers(out, ctx, node, env, &mod_pad, None)?;
            emit_frame_modifier(out, ctx, node, env, &mod_pad, is_root)?;
            emit_background_modifiers(out, ctx, node, env, &mod_pad)?;
            emit_clip_shape_modifier(out, ctx, node, env, &mod_pad, false, "0")?;
            emit_shadow_modifier(out, ctx, node, env, &mod_pad, "0")?;
            emit_border_overlay(out, ctx, node, env, &mod_pad, "0")?;
            emit_swift_margin_modifiers(out, ctx, node, env, &mod_pad)?;
            let _ = writeln!(out, "{mod_pad}.id({view_id_expr})");
            emit_anim(out, &mod_pad)?;
        }
        ViewKind::Slider => {
            let bind_prop = node.prop("bind").ok_or_else(|| {
                CompileError::Internal("slider node missing :bind".to_string())
            })?;
            let (raw_state_name, state_ref, raw_binding_expr) =
                emit_swift_state_bind(ctx, bind_prop, "slider")?;
            let is_int = matches!(env.get(raw_state_name), Some(ValueType::Int));
            let min_expr = match node.prop("min") {
                Some(p) => as_swift_double(emit_double_value_swift(ctx, &p.value, env)?),
                None => "Double(0)".to_string(),
            };
            let max_expr = match node.prop("max") {
                Some(p) => as_swift_double(emit_double_value_swift(ctx, &p.value, env)?),
                None => "Double(100)".to_string(),
            };
            let binding_expr = if is_int {
                format!(
                    "Binding(get: {{ Double({state_ref}) }}, set: {{ {state_ref} = Int($0.rounded()) }})"
                )
            } else {
                raw_binding_expr
            };
            let mod_pad = format!("{pad}    ");
            if let Some(step) = node.prop("step") {
                let step_expr = as_swift_double(emit_double_value_swift(ctx, &step.value, env)?);
                let _ = writeln!(
                    out,
                    "{pad}Slider(value: {binding_expr}, in: {min_expr}...{max_expr}, step: {step_expr})"
                );
            } else {
                let _ = writeln!(
                    out,
                    "{pad}Slider(value: {binding_expr}, in: {min_expr}...{max_expr})"
                );
            }
            if node_has_prop_or_state(node, "accent") {
                let accent_val = emit_stateful_color_prop(ctx, node, "accent", env, "Color.accentColor")?;
                let _ = writeln!(out, "{mod_pad}.tint({accent_val})");
            }
            emit_swift_disabled_modifier(out, ctx, node, env, &mod_pad)?;
            emit_swift_padding_modifiers(out, ctx, node, env, &mod_pad, None)?;
            emit_frame_modifier(out, ctx, node, env, &mod_pad, is_root)?;
            emit_background_modifiers(out, ctx, node, env, &mod_pad)?;
            emit_clip_shape_modifier(out, ctx, node, env, &mod_pad, false, "0")?;
            emit_shadow_modifier(out, ctx, node, env, &mod_pad, "0")?;
            emit_border_overlay(out, ctx, node, env, &mod_pad, "0")?;
            emit_swift_margin_modifiers(out, ctx, node, env, &mod_pad)?;
            emit_swift_on_change_modifier(
                out,
                ctx,
                node,
                node_id,
                &state_ref,
                actions,
                env,
                &mod_pad,
                indent + 1,
            )?;
            let _ = writeln!(out, "{mod_pad}.id({view_id_expr})");
            emit_anim(out, &mod_pad)?;
        }
        ViewKind::Select => {
            let bind_prop = node.prop("bind").ok_or_else(|| {
                CompileError::Internal("select node missing :bind".to_string())
            })?;
            let (_raw, state_ref, binding_expr) =
                emit_swift_state_bind(ctx, bind_prop, "select")?;
            let opt_nodes = option_children(node);
            let needs_menu = opt_nodes
                .iter()
                .any(|o| !o.children.is_empty() || prop_icon(o).is_some());
            let placeholder_expr = match node.prop("placeholder") {
                Some(p) => Some(emit_string_prop(ctx, &p.value, env)?),
                None => None,
            };
            let mod_pad = format!("{pad}    ");
            let size = match node.prop("size") {
                Some(p) => emit_dimension_prop(ctx, &p.value, env)?,
                None => "16".to_string(),
            };
            let font_expr = emit_font_expr(node, &size, "regular");
            let fg = emit_stateful_color_prop(ctx, node, "color", env, "Color.primary")?;
            let change_targets = ctx
                .screen
                .map(|screen| {
                    refinel_core::collect_animation_trigger_targets(&screen.view, "change", node_id)
                })
                .unwrap_or_default();
            let change_action = node.prop("on-change").and_then(|c| match &c.value {
                PropValue::ActionCall { name, args } => Some((name.as_str(), args.as_slice())),
                _ => None,
            });
            let child_ctx = EmitCtx {
                parent_flex_axis: None,
                ..*ctx
            };
            let mut emitted_via_menu = false;
            if needs_menu {
                emitted_via_menu = true;
                let opt_vals = collect_option_values_and_disabled(&opt_nodes, ctx, env)?;
                let _ = writeln!(out, "{pad}Menu {{");
                for (idx, opt) in opt_nodes.iter().enumerate() {
                    let (val_lit, dis_expr) = &opt_vals[idx];
                    let _ = writeln!(out, "{pad}    Button(action: {{");
                    let _ = writeln!(out, "{pad}        if {state_ref} != {val_lit} {{");
                    let _ = writeln!(out, "{pad}            {state_ref} = {val_lit}");
                    if let Some((name, args)) = change_action {
                        emit_swift_single_action_call(
                            out,
                            name,
                            args,
                            actions,
                            env,
                            ctx,
                            indent + 3,
                        )?;
                    }
                    for target in &change_targets {
                        let _ = writeln!(
                            out,
                            "{pad}            __refinelMotionReplay[{}, default: 0] += 1",
                            swift_string_literal(target)
                        );
                    }
                    let _ = writeln!(out, "{pad}        }}");
                    let _ = writeln!(out, "{pad}    }}) {{");
                    let _ = writeln!(out, "{pad}        HStack(spacing: 6) {{");
                    emit_swift_option_content(
                        out,
                        &child_ctx,
                        opt,
                        node,
                        &size,
                        &font_expr,
                        &fg,
                        env,
                        actions,
                        indent + 3,
                        loop_counter,
                        loop_entries,
                    )?;
                    let _ = writeln!(out, "{pad}            if {state_ref} == {val_lit} {{");
                    let _ = writeln!(out, "{pad}                Image(systemName: \"checkmark\")");
                    let _ = writeln!(out, "{pad}            }}");
                    let _ = writeln!(out, "{pad}        }}");
                    let _ = writeln!(out, "{pad}    }}");
                    if let Some(dis) = dis_expr {
                        let _ = writeln!(out, "{pad}    .disabled({dis})");
                    }
                }
                let _ = writeln!(out, "{pad}}} label: {{");
                let _ = writeln!(out, "{pad}    HStack(spacing: 6) {{");
                let _ = writeln!(out, "{pad}        Text({{ () -> String in");
                for (idx, opt) in opt_nodes.iter().enumerate() {
                    let (val_lit, _) = &opt_vals[idx];
                    let display = emit_option_summary_label(opt, val_lit, ctx, env)?;
                    let _ = writeln!(
                        out,
                        "{pad}            if {state_ref} == {val_lit} {{ return {display} }}"
                    );
                }
                let fallback_label = placeholder_expr
                    .clone()
                    .unwrap_or_else(|| state_ref.clone());
                let _ = writeln!(out, "{pad}            return {fallback_label}");
                let _ = writeln!(out, "{pad}        }}())");
                let _ = writeln!(
                    out,
                    "{pad}        Image(systemName: \"chevron.up.chevron.down\").font(.system(size: 11))"
                );
                let _ = writeln!(out, "{pad}    }}");
                let _ = writeln!(out, "{pad}}}");
            } else if !opt_nodes.is_empty() {
                let opt_vals = collect_option_values_and_disabled(&opt_nodes, ctx, env)?;
                let sel_binding = emit_guarded_selection_binding(
                    &state_ref,
                    &binding_expr,
                    &opt_vals,
                    None,
                    &[],
                    ctx,
                    actions,
                    env,
                    indent,
                )?;
                let picker_label = placeholder_expr.as_deref().unwrap_or("\"\"");
                let _ = writeln!(out, "{pad}Picker({picker_label}, selection: {sel_binding}) {{");
                if let Some(ph) = &placeholder_expr {
                    let _ = writeln!(out, "{pad}    if {state_ref}.isEmpty {{");
                    let _ = writeln!(out, "{pad}        Text({ph}).tag(\"\")");
                    let _ = writeln!(out, "{pad}    }}");
                }
                for (idx, opt) in opt_nodes.iter().enumerate() {
                    let (val_lit, dis_expr) = &opt_vals[idx];
                    let display = emit_option_summary_label(opt, val_lit, ctx, env)?;
                    if let Some(dis) = dis_expr {
                        let _ = writeln!(
                            out,
                            "{pad}    Text({display}).tag({val_lit}).disabled({dis})"
                        );
                    } else {
                        let _ = writeln!(out, "{pad}    Text({display}).tag({val_lit})");
                    }
                }
                let _ = writeln!(out, "{pad}}}");
                let _ = writeln!(out, "{mod_pad}.pickerStyle(.menu)");
                let _ = writeln!(out, "{mod_pad}.labelsHidden()");
            } else {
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
                let picker_label = placeholder_expr.as_deref().unwrap_or("\"\"");
                let _ = writeln!(out, "{pad}Picker({picker_label}, selection: {binding_expr}) {{");
                if let Some(ph) = &placeholder_expr {
                    let _ = writeln!(out, "{pad}    if {state_ref}.isEmpty {{");
                    let _ = writeln!(out, "{pad}        Text({ph}).tag(\"\")");
                    let _ = writeln!(out, "{pad}    }}");
                }
                let _ = writeln!(out, "{pad}    ForEach({options_expr}, id: \\.self) {{ option in");
                let _ = writeln!(out, "{pad}        Text(option).tag(option)");
                let _ = writeln!(out, "{pad}    }}");
                let _ = writeln!(out, "{pad}}}");
                let _ = writeln!(out, "{mod_pad}.pickerStyle(.menu)");
                let _ = writeln!(out, "{mod_pad}.labelsHidden()");
            }
            if node.prop("font").is_some()
                || node.prop("weight").is_some()
                || node.prop("size").is_some()
            {
                let _ = writeln!(out, "{mod_pad}.font({font_expr})");
            }
            if node_has_prop_or_state(node, "color") {
                let _ = writeln!(out, "{mod_pad}.foregroundStyle({fg})");
            }
            if node_has_prop_or_state(node, "accent") {
                let accent_val = emit_stateful_color_prop(ctx, node, "accent", env, "Color.accentColor")?;
                let _ = writeln!(out, "{mod_pad}.tint({accent_val})");
            }
            emit_swift_disabled_modifier(out, ctx, node, env, &mod_pad)?;
            emit_swift_padding_modifiers(out, ctx, node, env, &mod_pad, None)?;
            emit_frame_modifier(out, ctx, node, env, &mod_pad, is_root)?;
            emit_background_modifiers(out, ctx, node, env, &mod_pad)?;
            emit_clip_shape_modifier(out, ctx, node, env, &mod_pad, false, "0")?;
            emit_shadow_modifier(out, ctx, node, env, &mod_pad, "0")?;
            emit_border_overlay(out, ctx, node, env, &mod_pad, "0")?;
            emit_swift_margin_modifiers(out, ctx, node, env, &mod_pad)?;
            if !emitted_via_menu {
                emit_swift_on_change_modifier(
                    out,
                    ctx,
                    node,
                    node_id,
                    &state_ref,
                    actions,
                    env,
                    &mod_pad,
                    indent + 1,
                )?;
            }
            let _ = writeln!(out, "{mod_pad}.id({view_id_expr})");
            emit_anim(out, &mod_pad)?;
        }
        ViewKind::DatePicker => {
            let bind_prop = node.prop("bind").ok_or_else(|| {
                CompileError::Internal("date-picker node missing :bind".to_string())
            })?;
            let (_raw, state_ref, _binding_expr) =
                emit_swift_state_bind(ctx, bind_prop, "date-picker")?;
            let min_date = match node.prop("min") {
                Some(p) => Some(emit_string_prop(ctx, &p.value, env)?),
                None => None,
            };
            let max_date = match node.prop("max") {
                Some(p) => Some(emit_string_prop(ctx, &p.value, env)?),
                None => None,
            };
            let mod_pad = format!("{pad}    ");
            if min_date.is_some() || max_date.is_some() {
                let min_arg = min_date.as_deref().unwrap_or("nil");
                let max_arg = max_date.as_deref().unwrap_or("nil");
                let _ = writeln!(out, "{pad}RefinelDatePickerView(");
                let _ = writeln!(out, "{pad}    selection: Binding(");
                let _ = writeln!(
                    out,
                    "{pad}        get: {{ RefinelDateHelper.parseISO({state_ref}) ?? Date() }},"
                );
                let _ = writeln!(
                    out,
                    "{pad}        set: {{ {state_ref} = RefinelDateHelper.formatISO($0) }}"
                );
                let _ = writeln!(out, "{pad}    ),");
                let _ = writeln!(out, "{pad}    minDate: {min_arg},");
                let _ = writeln!(out, "{pad}    maxDate: {max_arg}");
                let _ = writeln!(out, "{pad})");
            } else {
                let _ = writeln!(out, "{pad}DatePicker(\"\", selection: Binding(");
                let _ = writeln!(
                    out,
                    "{pad}    get: {{ RefinelDateHelper.parseISO({state_ref}) ?? Date() }},"
                );
                let _ = writeln!(
                    out,
                    "{pad}    set: {{ {state_ref} = RefinelDateHelper.formatISO($0) }}"
                );
                let _ = writeln!(out, "{pad}), displayedComponents: .date)");
            }
            let _ = writeln!(out, "{mod_pad}.labelsHidden()");
            if node_has_prop_or_state(node, "accent") {
                let accent_val = emit_stateful_color_prop(ctx, node, "accent", env, "Color.accentColor")?;
                let _ = writeln!(out, "{mod_pad}.tint({accent_val})");
            }
            emit_swift_disabled_modifier(out, ctx, node, env, &mod_pad)?;
            emit_swift_padding_modifiers(out, ctx, node, env, &mod_pad, None)?;
            emit_frame_modifier(out, ctx, node, env, &mod_pad, is_root)?;
            emit_background_modifiers(out, ctx, node, env, &mod_pad)?;
            emit_clip_shape_modifier(out, ctx, node, env, &mod_pad, false, "0")?;
            emit_shadow_modifier(out, ctx, node, env, &mod_pad, "0")?;
            emit_border_overlay(out, ctx, node, env, &mod_pad, "0")?;
            emit_swift_margin_modifiers(out, ctx, node, env, &mod_pad)?;
            emit_swift_on_change_modifier(
                out,
                ctx,
                node,
                node_id,
                &state_ref,
                actions,
                env,
                &mod_pad,
                indent + 1,
            )?;
            let _ = writeln!(out, "{mod_pad}.id({view_id_expr})");
            emit_anim(out, &mod_pad)?;
        }
        ViewKind::Spinner => {
            let size = match node.prop("size") {
                Some(p) => emit_dimension_prop(ctx, &p.value, env)?,
                None => "24".to_string(),
            };
            let mod_pad = format!("{pad}    ");
            let _ = writeln!(out, "{pad}ProgressView()");
            let _ = writeln!(out, "{mod_pad}.progressViewStyle(.circular)");
            if node_has_prop_or_state(node, "color") {
                let c_val = emit_stateful_color_prop(ctx, node, "color", env, "Color.accentColor")?;
                let _ = writeln!(out, "{mod_pad}.tint({c_val})");
            }
            emit_swift_padding_modifiers(out, ctx, node, env, &mod_pad, None)?;
            if node.prop("width").is_some()
                || node.prop("height").is_some()
                || node.prop("min-width").is_some()
                || node.prop("max-width").is_some()
                || node.prop("min-height").is_some()
                || node.prop("max-height").is_some()
                || node.prop("flex").is_some()
            {
                emit_frame_modifier(out, ctx, node, env, &mod_pad, is_root)?;
            } else {
                let _ = writeln!(out, "{mod_pad}.frame(width: {size}, height: {size})");
            }
            emit_background_modifiers(out, ctx, node, env, &mod_pad)?;
            emit_clip_shape_modifier(out, ctx, node, env, &mod_pad, false, "0")?;
            emit_shadow_modifier(out, ctx, node, env, &mod_pad, "0")?;
            emit_border_overlay(out, ctx, node, env, &mod_pad, "0")?;
            emit_swift_margin_modifiers(out, ctx, node, env, &mod_pad)?;
            let _ = writeln!(out, "{mod_pad}.id({view_id_expr})");
            emit_anim(out, &mod_pad)?;
        }
        ViewKind::Divider => {
            let vertical = prop_keyword(node, "orientation") == Some("vertical");
            let thickness = match node.prop("thickness") {
                Some(p) => emit_dimension_prop(ctx, &p.value, env)?,
                None => "1".to_string(),
            };
            let color = emit_stateful_color_prop(
                ctx,
                node,
                "color",
                env,
                "Color.secondary.opacity(0.25)",
            )?;
            let mod_pad = format!("{pad}    ");
            let _ = writeln!(out, "{pad}Rectangle()");
            let _ = writeln!(out, "{mod_pad}.fill({color})");
            if vertical {
                let _ = writeln!(out, "{mod_pad}.frame(width: {thickness})");
            } else {
                let _ = writeln!(out, "{mod_pad}.frame(height: {thickness})");
            }
            emit_frame_modifier(out, ctx, node, env, &mod_pad, is_root)?;
            emit_swift_margin_modifiers(out, ctx, node, env, &mod_pad)?;
            let _ = writeln!(out, "{mod_pad}.id({view_id_expr})");
            emit_anim(out, &mod_pad)?;
        }
        ViewKind::Spacer => {
            let _ = writeln!(out, "{pad}Spacer(minLength: 0)");
            let mod_pad = format!("{pad}    ");
            emit_frame_modifier(out, ctx, node, env, &mod_pad, false)?;
            let _ = writeln!(out, "{mod_pad}.id({view_id_expr})");
            if let Some(flex_prop) = node.prop("flex") {
                let w = emit_flex_weight_swift(ctx, &flex_prop.value, env)?;
                let _ = writeln!(out, "{mod_pad}.layoutValue(key: RefinelFlexKey.self, value: {w})");
            } else if (ctx.parent_flex_axis == Some(FlexAxis::Horizontal)
                && node.prop("width").is_none())
                || (ctx.parent_flex_axis == Some(FlexAxis::Vertical)
                    && node.prop("height").is_none())
            {
                let _ = writeln!(out, "{mod_pad}.layoutValue(key: RefinelFlexKey.self, value: 1)");
            }
        }
        ViewKind::If => {
            let cond = node.condition.as_ref().ok_or_else(|| {
                CompileError::Internal("if view node missing condition".to_string())
            })?;
            let cond_code = emit_expr(cond, env, Some(&ValueType::Bool), true, ctx)?;
            if let Some((tr_kw, _dur_ms)) = if_transition_spec(node) {
                let tr_expr = swift_transition_expr(tr_kw);
                let child = &node.children[0];
                let child_needs_group = matches!(child.kind, ViewKind::If | ViewKind::For)
                    || matches!(
                        child.prop("visible").map(|p| &p.value),
                        Some(PropValue::Expr { .. })
                    );
                let _ = writeln!(out, "{pad}if {cond_code} {{");
                if child_needs_group {
                    let group_ctor = if swift_shadows_type(app, "Group") {
                        "SwiftUI.Group"
                    } else {
                        "Group"
                    };
                    let _ = writeln!(out, "{pad}    {group_ctor} {{");
                    emit_view_node(
                        out,
                        ctx,
                        child,
                        env,
                        actions,
                        indent + 2,
                        is_root,
                        loop_counter,
                        loop_entries,
                    )?;
                    let _ = writeln!(out, "{pad}    }}");
                } else {
                    emit_view_node(
                        out,
                        ctx,
                        child,
                        env,
                        actions,
                        indent + 1,
                        is_root,
                        loop_counter,
                        loop_entries,
                    )?;
                }
                let _ = writeln!(out, "{pad}    .transition({tr_expr})");
                if let Some(else_child) = node.children.get(1) {
                    let else_needs_group = matches!(else_child.kind, ViewKind::If | ViewKind::For)
                        || matches!(
                            else_child.prop("visible").map(|p| &p.value),
                            Some(PropValue::Expr { .. })
                        );
                    let _ = writeln!(out, "{pad}}} else {{");
                    if else_needs_group {
                        let group_ctor = if swift_shadows_type(app, "Group") {
                            "SwiftUI.Group"
                        } else {
                            "Group"
                        };
                        let _ = writeln!(out, "{pad}    {group_ctor} {{");
                        emit_view_node(
                            out,
                            ctx,
                            else_child,
                            env,
                            actions,
                            indent + 2,
                            is_root,
                            loop_counter,
                            loop_entries,
                        )?;
                        let _ = writeln!(out, "{pad}    }}");
                    } else {
                        emit_view_node(
                            out,
                            ctx,
                            else_child,
                            env,
                            actions,
                            indent + 1,
                            is_root,
                            loop_counter,
                            loop_entries,
                        )?;
                    }
                    let _ = writeln!(out, "{pad}    .transition({tr_expr})");
                }
                let _ = writeln!(out, "{pad}}}");
            } else {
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
                emit_swift_state_if_transition_animation(out, ctx, node, env, &pad)?;
                emit_anim(out, &pad)?;
            }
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
            let mut loop_locals: Vec<&str> = ctx.local_names.to_vec();
            loop_locals.push(for_loop.item_name.as_str());
            let loop_ctx = EmitCtx {
                local_names: &loop_locals,
                ..*ctx
            };

            let entry_idx = *loop_counter;
            *loop_counter += 1;
            let entry_var = format!("__entry{entry_idx}");

            let data_expr = if let Some(key_expr) = &for_loop.key {
                let key_code = emit_expr(key_expr, &loop_env, None, true, &loop_ctx)?;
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
                &loop_ctx,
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
        ViewKind::Progress => {
            let mod_pad = format!("{pad}    ");
            if let Some(val_prop) = node.prop("value") {
                let val_expr = as_swift_double(emit_double_value_swift(ctx, &val_prop.value, env)?);
                let max_expr = match node.prop("max") {
                    Some(p) => as_swift_double(emit_double_value_swift(ctx, &p.value, env)?),
                    None => "Double(1.0)".to_string(),
                };
                let _ = writeln!(
                    out,
                    "{pad}ProgressView(value: Swift.min(Swift.max({val_expr}, 0.0), Swift.max({max_expr}, 0.0001)), total: Swift.max({max_expr}, 0.0001))"
                );
            } else {
                let _ = writeln!(out, "{pad}ProgressView()");
            }
            let _ = writeln!(out, "{mod_pad}.progressViewStyle(.linear)");
            if node_has_prop_or_state(node, "color") {
                let c_val = emit_stateful_color_prop(ctx, node, "color", env, "Color.accentColor")?;
                let _ = writeln!(out, "{mod_pad}.tint({c_val})");
            }
            emit_swift_padding_modifiers(out, ctx, node, env, &mod_pad, None)?;
            emit_frame_modifier(out, ctx, node, env, &mod_pad, is_root)?;
            emit_clip_shape_modifier(out, ctx, node, env, &mod_pad, false, "0")?;
            emit_shadow_modifier(out, ctx, node, env, &mod_pad, "0")?;
            emit_border_overlay(out, ctx, node, env, &mod_pad, "0")?;
            emit_swift_margin_modifiers(out, ctx, node, env, &mod_pad)?;
            let _ = writeln!(out, "{mod_pad}.id({view_id_expr})");
            emit_anim(out, &mod_pad)?;
        }
        ViewKind::Segmented => {
            let bind_prop = node.prop("bind").ok_or_else(|| {
                CompileError::Internal("segmented node missing :bind".to_string())
            })?;
            let (_raw, state_ref, binding_expr) =
                emit_swift_state_bind(ctx, bind_prop, "segmented")?;
            let opt_nodes = option_children(node);
            // Hybrid HStack whenever any option has primitive children OR both :label and :icon
            // (UIKit strips icons and AppKit displays only one of text/image in Picker(.segmented)).
            let needs_hybrid = opt_nodes.iter().any(|o| {
                !o.children.is_empty() || (o.prop("label").is_some() && prop_icon(o).is_some())
            });
            let mod_pad = format!("{pad}    ");
            let size = match node.prop("size") {
                Some(p) => emit_dimension_prop(ctx, &p.value, env)?,
                None => "13".to_string(),
            };
            let font_expr = emit_font_expr(node, &size, "medium");
            let fg = emit_stateful_color_prop(ctx, node, "color", env, "Color.primary")?;
            let has_accent = node_has_prop_or_state(node, "accent");
            let accent_val = emit_stateful_color_prop(ctx, node, "accent", env, "Color.accentColor")?;
            let change_targets = ctx
                .screen
                .map(|screen| {
                    refinel_core::collect_animation_trigger_targets(&screen.view, "change", node_id)
                })
                .unwrap_or_default();
            let change_action = node.prop("on-change").and_then(|c| match &c.value {
                PropValue::ActionCall { name, args } => Some((name.as_str(), args.as_slice())),
                _ => None,
            });
            let child_ctx = EmitCtx {
                parent_flex_axis: None,
                ..*ctx
            };
            let mut emitted_hybrid = false;
            if needs_hybrid {
                emitted_hybrid = true;
                let opt_vals = collect_option_values_and_disabled(&opt_nodes, ctx, env)?;
                let _ = writeln!(out, "{pad}HStack(spacing: 2) {{");
                for (idx, opt) in opt_nodes.iter().enumerate() {
                    let (val_lit, dis_expr) = &opt_vals[idx];
                    let sel_expr = format!("({state_ref} == {val_lit})");
                    let _ = writeln!(out, "{pad}    Button(action: {{");
                    let _ = writeln!(out, "{pad}        if {state_ref} != {val_lit} {{");
                    let _ = writeln!(out, "{pad}            {state_ref} = {val_lit}");
                    if let Some((name, args)) = change_action {
                        emit_swift_single_action_call(
                            out,
                            name,
                            args,
                            actions,
                            env,
                            ctx,
                            indent + 3,
                        )?;
                    }
                    for target in &change_targets {
                        let _ = writeln!(
                            out,
                            "{pad}            __refinelMotionReplay[{}, default: 0] += 1",
                            swift_string_literal(target)
                        );
                    }
                    let _ = writeln!(out, "{pad}        }}");
                    let _ = writeln!(out, "{pad}    }}) {{");
                    let _ = writeln!(out, "{pad}        HStack(spacing: 4) {{");
                    emit_swift_option_content(
                        out,
                        &child_ctx,
                        opt,
                        node,
                        &size,
                        &font_expr,
                        &fg,
                        env,
                        actions,
                        indent + 3,
                        loop_counter,
                        loop_entries,
                    )?;
                    let _ = writeln!(out, "{pad}        }}");
                    let _ = writeln!(out, "{pad}        .padding(.horizontal, 10)");
                    let _ = writeln!(out, "{pad}        .padding(.vertical, 6)");
                    let _ = writeln!(out, "{pad}        .frame(maxWidth: .infinity)");
                    if opt.children.is_empty() && has_accent {
                        let _ = writeln!(
                            out,
                            "{pad}        .foregroundStyle({sel_expr} ? Color.white : {fg})"
                        );
                    }
                    let pill_fill = if !opt.children.is_empty() && has_accent {
                        format!("{sel_expr} ? ({accent_val}).opacity(0.18) : Color.clear")
                    } else if has_accent {
                        format!("{sel_expr} ? {accent_val} : Color.clear")
                    } else {
                        format!(
                            "{sel_expr} ? Color.primary.opacity(0.14) : Color.clear"
                        )
                    };
                    let _ = writeln!(
                        out,
                        "{pad}        .background({pill_fill}, in: RoundedRectangle(cornerRadius: 6, style: .continuous))"
                    );
                    let _ = writeln!(out, "{pad}        .contentShape(Rectangle())");
                    let _ = writeln!(out, "{pad}    }}");
                    let _ = writeln!(out, "{pad}    .buttonStyle(.plain)");
                    if let Some(dis) = dis_expr {
                        let _ = writeln!(out, "{pad}    .disabled({dis})");
                    }
                    let _ = writeln!(
                        out,
                        "{pad}    .accessibilityAddTraits({sel_expr} ? [.isButton, .isSelected] : .isButton)"
                    );
                }
                let _ = writeln!(out, "{pad}}}");
                let _ = writeln!(out, "{mod_pad}.padding(2)");
                let _ = writeln!(
                    out,
                    "{mod_pad}.background(Color.primary.opacity(0.08), in: RoundedRectangle(cornerRadius: 8, style: .continuous))"
                );
            } else if !opt_nodes.is_empty() {
                let opt_vals = collect_option_values_and_disabled(&opt_nodes, ctx, env)?;
                let sel_binding = emit_guarded_selection_binding(
                    &state_ref,
                    &binding_expr,
                    &opt_vals,
                    None,
                    &[],
                    ctx,
                    actions,
                    env,
                    indent,
                )?;
                let _ = writeln!(out, "{pad}Picker(\"\", selection: {sel_binding}) {{");
                for (idx, opt) in opt_nodes.iter().enumerate() {
                    let (val_lit, dis_expr) = &opt_vals[idx];
                    let item = if let Some(icon_name) = prop_icon(opt) {
                        swift_icon_expr(icon_name, &size)
                    } else {
                        let display = emit_option_summary_label(opt, val_lit, ctx, env)?;
                        format!("Text({display})")
                    };
                    if let Some(dis) = dis_expr {
                        let _ = writeln!(out, "{pad}    {item}.tag({val_lit}).disabled({dis})");
                    } else {
                        let _ = writeln!(out, "{pad}    {item}.tag({val_lit})");
                    }
                }
                let _ = writeln!(out, "{pad}}}");
                let _ = writeln!(out, "{mod_pad}.pickerStyle(.segmented)");
                let _ = writeln!(out, "{mod_pad}.labelsHidden()");
            } else {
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
                let _ = writeln!(out, "{mod_pad}.pickerStyle(.segmented)");
                let _ = writeln!(out, "{mod_pad}.labelsHidden()");
            }
            if !emitted_hybrid && node_has_prop_or_state(node, "color") {
                let _ = writeln!(out, "{mod_pad}.foregroundStyle({fg})");
            }
            if !emitted_hybrid && has_accent {
                let _ = writeln!(out, "{mod_pad}.tint({accent_val})");
            }
            emit_swift_disabled_modifier(out, ctx, node, env, &mod_pad)?;
            emit_swift_padding_modifiers(out, ctx, node, env, &mod_pad, None)?;
            emit_frame_modifier(out, ctx, node, env, &mod_pad, is_root)?;
            emit_background_modifiers(out, ctx, node, env, &mod_pad)?;
            emit_clip_shape_modifier(out, ctx, node, env, &mod_pad, false, "0")?;
            emit_shadow_modifier(out, ctx, node, env, &mod_pad, "0")?;
            emit_border_overlay(out, ctx, node, env, &mod_pad, "0")?;
            emit_swift_margin_modifiers(out, ctx, node, env, &mod_pad)?;
            if !emitted_hybrid {
                emit_swift_on_change_modifier(
                    out,
                    ctx,
                    node,
                    node_id,
                    &state_ref,
                    actions,
                    env,
                    &mod_pad,
                    indent + 1,
                )?;
            }
            let _ = writeln!(out, "{mod_pad}.id({view_id_expr})");
            emit_anim(out, &mod_pad)?;
        }
        ViewKind::Stepper => {
            let has_children = !node.children.is_empty();
            let bind_prop = node.prop("bind").ok_or_else(|| {
                CompileError::Internal("stepper node missing :bind".to_string())
            })?;
            let (raw_state_name, state_ref, binding_expr) =
                emit_swift_state_bind(ctx, bind_prop, "stepper")?;
            let is_int = matches!(env.get(raw_state_name), Some(ValueType::Int));
            let (range_expr, step_expr) = if is_int {
                let min_v = match node.prop("min").map(|p| &p.value) {
                    Some(PropValue::Literal(LiteralValue::Int(i))) => i.to_string(),
                    Some(PropValue::Expr { expr, .. }) => {
                        emit_expr_coerced(expr, env, Some(&ValueType::Int), ctx)?
                    }
                    _ => "0".to_string(),
                };
                let max_v = match node.prop("max").map(|p| &p.value) {
                    Some(PropValue::Literal(LiteralValue::Int(i))) => i.to_string(),
                    Some(PropValue::Expr { expr, .. }) => {
                        emit_expr_coerced(expr, env, Some(&ValueType::Int), ctx)?
                    }
                    _ => "100".to_string(),
                };
                let step_v = match node.prop("step").map(|p| &p.value) {
                    Some(PropValue::Literal(LiteralValue::Int(i))) => (*i).max(1).to_string(),
                    Some(PropValue::Expr { expr, .. }) => {
                        let c = emit_expr_coerced(expr, env, Some(&ValueType::Int), ctx)?;
                        format!("Swift.max(1, {c})")
                    }
                    _ => "1".to_string(),
                };
                let range = if matches!(
                    (
                        node.prop("min").map(|p| &p.value),
                        node.prop("max").map(|p| &p.value)
                    ),
                    (
                        None | Some(PropValue::Literal(LiteralValue::Int(_))),
                        None | Some(PropValue::Literal(LiteralValue::Int(_)))
                    )
                ) {
                    format!("{min_v}...{max_v}")
                } else {
                    format!("{min_v}...Swift.max({min_v}, {max_v})")
                };
                (range, step_v)
            } else {
                let min_v = match node.prop("min") {
                    Some(p) => as_swift_double(emit_double_value_swift(ctx, &p.value, env)?),
                    None => "Double(0.0)".to_string(),
                };
                let max_v = match node.prop("max") {
                    Some(p) => as_swift_double(emit_double_value_swift(ctx, &p.value, env)?),
                    None => "Double(100.0)".to_string(),
                };
                let step_v = match node.prop("step") {
                    Some(p) => {
                        let s = as_swift_double(emit_double_value_swift(ctx, &p.value, env)?);
                        if matches!(&p.value, PropValue::Expr { .. }) {
                            format!("Swift.max(0.0001, {s})")
                        } else {
                            s
                        }
                    }
                    None => "Double(1.0)".to_string(),
                };
                let range = format!("{min_v}...Swift.max({min_v}, {max_v})");
                (range, step_v)
            };
            let label_display_expr = match node.prop("label").map(|p| &p.value) {
                Some(PropValue::Literal(LiteralValue::Str(s))) if !s.is_empty() => {
                    let mut escaped = String::from("\"");
                    push_swift_escaped(&mut escaped, s);
                    let _ = write!(escaped, ": \\({state_ref})\"");
                    escaped
                }
                Some(PropValue::Expr { expr, .. }) => {
                    let lbl = emit_expr(expr, env, Some(&ValueType::String), true, ctx)?;
                    format!(
                        "{{ let __lbl = {lbl}; return __lbl.isEmpty ? \"\\({state_ref})\" : \"\\(__lbl): \\({state_ref})\" }}()"
                    )
                }
                _ => format!("\"\\({state_ref})\""),
            };
            let size = match node.prop("size") {
                Some(p) => emit_dimension_prop(ctx, &p.value, env)?,
                None => "16".to_string(),
            };
            let font_expr = emit_font_expr(node, &size, "regular");
            let fg = emit_stateful_color_prop(ctx, node, "color", env, ".primary")?;
            let mod_pad = format!("{pad}    ");
            let _ = writeln!(
                out,
                "{pad}Stepper(value: {binding_expr}, in: {range_expr}, step: {step_expr}) {{"
            );
            if has_children {
                let child_ctx = EmitCtx {
                    parent_flex_axis: None,
                    ..*ctx
                };
                let _ = writeln!(out, "{pad}    HStack(spacing: 8) {{");
                emit_swift_inline_children(
                    out,
                    &child_ctx,
                    &node.children,
                    env,
                    actions,
                    indent + 2,
                    loop_counter,
                    loop_entries,
                )?;
                let _ = writeln!(
                    out,
                    "{pad}        Text(\"\\({state_ref})\").font({font_expr}).foregroundStyle({fg}).monospacedDigit()"
                );
                let _ = writeln!(out, "{pad}    }}");
            } else {
                let _ = writeln!(out, "{pad}    Text({label_display_expr})");
                let _ = writeln!(out, "{pad}        .font({font_expr})");
                let _ = writeln!(out, "{pad}        .foregroundStyle({fg})");
            }
            let _ = writeln!(out, "{pad}}}");
            if node_has_prop_or_state(node, "accent") {
                let accent_val = emit_stateful_color_prop(ctx, node, "accent", env, "Color.accentColor")?;
                let _ = writeln!(out, "{mod_pad}.tint({accent_val})");
            }
            emit_swift_disabled_modifier(out, ctx, node, env, &mod_pad)?;
            emit_swift_padding_modifiers(out, ctx, node, env, &mod_pad, None)?;
            emit_frame_modifier(out, ctx, node, env, &mod_pad, is_root)?;
            emit_background_modifiers(out, ctx, node, env, &mod_pad)?;
            emit_clip_shape_modifier(out, ctx, node, env, &mod_pad, false, "0")?;
            emit_shadow_modifier(out, ctx, node, env, &mod_pad, "0")?;
            emit_border_overlay(out, ctx, node, env, &mod_pad, "0")?;
            emit_swift_margin_modifiers(out, ctx, node, env, &mod_pad)?;
            emit_swift_on_change_modifier(
                out,
                ctx,
                node,
                node_id,
                &state_ref,
                actions,
                env,
                &mod_pad,
                indent + 1,
            )?;
            let _ = writeln!(out, "{mod_pad}.id({view_id_expr})");
            emit_anim(out, &mod_pad)?;
        }
        ViewKind::Alert => {
            // Direct alert children are hoisted out of their parent container into `.alert(...)`
            // modifiers so they occupy zero layout space.
            let _ = writeln!(out, "{pad}EmptyView()");
        }
        ViewKind::Sheet
        | ViewKind::Dialog
        | ViewKind::Tab
        | ViewKind::Option
        | ViewKind::DisclosureHeader => {
            // Sheet and Dialog are hoisted to screen root with zero layout footprint;
            // Tab, Option, and DisclosureHeader are rendered by their parent containers.
            let _ = writeln!(out, "{pad}EmptyView()");
        }
        ViewKind::Tabs => {
            let bind_prop = node
                .prop("bind")
                .ok_or_else(|| CompileError::Internal("tabs node missing :bind".to_string()))?;
            let (_raw, state_ref, _binding_expr) = emit_swift_state_bind(ctx, bind_prop, "tabs")?;
            let is_bottom = prop_keyword(node, "position") == Some("bottom");
            let has_accent = node_has_prop_or_state(node, "accent");
            let accent = emit_stateful_color_prop(ctx, node, "accent", env, "Color.accentColor")?;
            let tab_children: Vec<&ViewNode> = node
                .children
                .iter()
                .filter(|c| c.kind == ViewKind::Tab)
                .collect();
            let change_targets = ctx
                .screen
                .map(|screen| {
                    refinel_core::collect_animation_trigger_targets(&screen.view, "change", node_id)
                })
                .unwrap_or_default();
            let change_action = node.prop("on-change").and_then(|c| match &c.value {
                PropValue::ActionCall { name, args } => Some((name.as_str(), args.as_slice())),
                _ => None,
            });
            let tab_child_ctx = EmitCtx {
                parent_flex_axis: None,
                ..*ctx
            };

            let mut tab_vals: Vec<String> = Vec::with_capacity(tab_children.len());
            let mut tab_disabled: Vec<Option<String>> = Vec::with_capacity(tab_children.len());
            let mut tab_static_disabled: Vec<Option<bool>> = Vec::with_capacity(tab_children.len());
            for tab in &tab_children {
                let val_str = match tab.prop("value").map(|p| &p.value) {
                    Some(PropValue::Literal(LiteralValue::Str(s))) => s.clone(),
                    _ => String::new(),
                };
                tab_vals.push(swift_string_literal(&val_str));
                let static_dis = if tab.states.iter().any(|s| s.prop("disabled").is_some()) {
                    None
                } else {
                    match tab.prop("disabled").map(|p| &p.value) {
                        None => Some(false),
                        Some(PropValue::Literal(LiteralValue::Bool(b))) => Some(*b),
                        _ => None,
                    }
                };
                tab_static_disabled.push(static_dis);
                if node_has_prop_or_state(tab, "disabled") {
                    tab_disabled.push(Some(emit_stateful_bool_prop(
                        ctx, tab, "disabled", env, false,
                    )?));
                } else {
                    tab_disabled.push(None);
                }
            }

            let active_tab_var = format!("__refinelActiveTab_{}", *loop_counter);
            let tab_binding_var = format!("__refinelTabBinding_{}", *loop_counter);
            *loop_counter += 1;
            let group_ctor = if swift_shadows_type(app, "Group") {
                "SwiftUI.Group"
            } else {
                "Group"
            };
            let _ = writeln!(out, "{pad}{group_ctor} {{");
            if !tab_vals.is_empty() {
                let _ = writeln!(out, "{pad}    let {active_tab_var}: String = {{");
                let _ = writeln!(out, "{pad}        let __cur = {state_ref}");
                let match_cond = tab_vals
                    .iter()
                    .map(|v| format!("__cur == {v}"))
                    .collect::<Vec<_>>()
                    .join(" || ");
                let _ = writeln!(out, "{pad}        if {match_cond} {{ return __cur }}");
                let mut emitted_unconditional = false;
                for (idx, val_lit) in tab_vals.iter().enumerate() {
                    match tab_static_disabled[idx] {
                        Some(false) => {
                            let _ = writeln!(out, "{pad}        return {val_lit}");
                            emitted_unconditional = true;
                            break;
                        }
                        Some(true) => {}
                        None => {
                            if let Some(dis_expr) = &tab_disabled[idx] {
                                let _ = writeln!(
                                    out,
                                    "{pad}        if !({dis_expr}) {{ return {val_lit} }}"
                                );
                            }
                        }
                    }
                }
                if !emitted_unconditional {
                    let _ = writeln!(out, "{pad}        return {}", tab_vals[0]);
                }
                let _ = writeln!(out, "{pad}    }}()");

                // safeTabBinding: M5 unmatched-state fallback + disabled-tab guard.
                let disabled_guard_terms: Vec<String> = tab_vals
                    .iter()
                    .enumerate()
                    .filter_map(|(idx, val_lit)| match (tab_static_disabled[idx], &tab_disabled[idx]) {
                        (Some(true), _) => Some(format!("__next == {val_lit}")),
                        (Some(false), _) => None,
                        (None, Some(dis_expr)) => Some(format!("(__next == {val_lit} && ({dis_expr}))")),
                        (None, None) => None,
                    })
                    .collect();
                let _ = writeln!(
                    out,
                    "{pad}    let {tab_binding_var} = Binding<String>(get: {{ {active_tab_var} }}, set: {{ __next in"
                );
                if !disabled_guard_terms.is_empty() {
                    let _ = writeln!(
                        out,
                        "{pad}        if {} {{ return }}",
                        disabled_guard_terms.join(" || ")
                    );
                }
                let _ = writeln!(out, "{pad}        if {state_ref} != __next {{");
                let _ = writeln!(out, "{pad}            {state_ref} = __next");
                if let Some((name, args)) = change_action {
                    emit_swift_single_action_call(out, name, args, actions, env, ctx, indent + 3)?;
                }
                for target in &change_targets {
                    let _ = writeln!(
                        out,
                        "{pad}            __refinelMotionReplay[{}, default: 0] += 1",
                        swift_string_literal(target)
                    );
                }
                let _ = writeln!(out, "{pad}        }}");
                let _ = writeln!(out, "{pad}    }})");

                let emit_native_tab_view = |out: &mut String, loop_counter: &mut usize| -> Result<(), CompileError> {
                    let _ = writeln!(out, "{pad}    TabView(selection: {tab_binding_var}) {{");
                    for (idx, tab) in tab_children.iter().enumerate() {
                        let val_lit = &tab_vals[idx];
                        let tab_body_children: Vec<&ViewNode> = tab.children.iter().collect();
                        let tab_has_tr = tab_body_children
                            .iter()
                            .any(|c| if_transition_spec(c).is_some());
                        let wrap_body = tab_body_children.len() != 1
                            || tab_has_tr
                            || matches!(
                                tab_body_children[0].kind,
                                ViewKind::If | ViewKind::For
                            );
                        if wrap_body {
                            let _ = writeln!(
                                out,
                                "{pad}        VStack(alignment: .leading, spacing: 0) {{"
                            );
                            for child in &tab_body_children {
                                emit_view_node(
                                    out,
                                    &tab_child_ctx,
                                    child,
                                    env,
                                    actions,
                                    indent + 3,
                                    false,
                                    loop_counter,
                                    loop_entries,
                                )?;
                            }
                            let _ = writeln!(out, "{pad}        }}");
                            emit_swift_child_transition_animations(
                                out,
                                &tab_child_ctx,
                                &tab_body_children,
                                env,
                                &format!("{pad}        "),
                            )?;
                        } else {
                            emit_view_node(
                                out,
                                &tab_child_ctx,
                                tab_body_children[0],
                                env,
                                actions,
                                indent + 2,
                                false,
                                loop_counter,
                                loop_entries,
                            )?;
                        }
                        let _ = writeln!(out, "{pad}        .tabItem {{");
                        emit_swift_tab_item_label(out, tab, val_lit, ctx, env, &format!("{pad}            "))?;
                        let _ = writeln!(out, "{pad}        }}");
                        let _ = writeln!(out, "{pad}        .tag({val_lit})");
                    }
                    let _ = writeln!(out, "{pad}    }}");
                    if !is_root && node.prop("height").is_none() {
                        // Prevent nested TabView inside VStack/ScrollView from collapsing to 0 height.
                        let _ = writeln!(out, "{pad}    .frame(minHeight: 160)");
                    }
                    if has_accent {
                        let _ = writeln!(out, "{pad}    .tint({accent})");
                    }
                    Ok(())
                };

                let emit_segmented_tab_picker = |out: &mut String| -> Result<(), CompileError> {
                    let _ = writeln!(out, "{pad}    Picker(\"\", selection: {tab_binding_var}) {{");
                    for (idx, tab) in tab_children.iter().enumerate() {
                        let val_lit = &tab_vals[idx];
                        let label_expr = emit_option_summary_label(tab, val_lit, ctx, env)?;
                        if let Some(dis_expr) = &tab_disabled[idx] {
                            let _ = writeln!(
                                out,
                                "{pad}        Text({label_expr}).tag({val_lit}).disabled({dis_expr})"
                            );
                        } else {
                            let _ = writeln!(out, "{pad}        Text({label_expr}).tag({val_lit})");
                        }
                    }
                    let _ = writeln!(out, "{pad}    }}");
                    let _ = writeln!(out, "{pad}    .pickerStyle(.segmented)");
                    let _ = writeln!(out, "{pad}    .labelsHidden()");
                    if has_accent {
                        let _ = writeln!(out, "{pad}    .tint({accent})");
                    }
                    Ok(())
                };

                let emit_tab_body = |out: &mut String, loop_counter: &mut usize| -> Result<(), CompileError> {
                    if is_bottom {
                        let _ = writeln!(out, "{pad}    ZStack(alignment: .topLeading) {{");
                    } else {
                        let _ = writeln!(out, "{pad}    {group_ctor} {{");
                    }
                    for (idx, tab) in tab_children.iter().enumerate() {
                        let val_lit = &tab_vals[idx];
                        let kw = if idx == 0 { "if" } else { "} else if" };
                        let _ = writeln!(out, "{pad}        {kw} {active_tab_var} == {val_lit} {{");
                        let tab_body_children: Vec<&ViewNode> = tab.children.iter().collect();
                        let tab_has_tr = tab_body_children
                            .iter()
                            .any(|c| if_transition_spec(c).is_some());
                        if tab_body_children.len() == 1 && !tab_has_tr {
                            emit_view_node(
                                out,
                                &tab_child_ctx,
                                tab_body_children[0],
                                env,
                                actions,
                                indent + 3,
                                false,
                                loop_counter,
                                loop_entries,
                            )?;
                        } else {
                            let _ = writeln!(
                                out,
                                "{pad}            VStack(alignment: .leading, spacing: 0) {{"
                            );
                            for child in &tab_body_children {
                                emit_view_node(
                                    out,
                                    &tab_child_ctx,
                                    child,
                                    env,
                                    actions,
                                    indent + 4,
                                    false,
                                    loop_counter,
                                    loop_entries,
                                )?;
                            }
                            let _ = writeln!(out, "{pad}            }}");
                            emit_swift_child_transition_animations(
                                out,
                                &tab_child_ctx,
                                &tab_body_children,
                                env,
                                &format!("{pad}            "),
                            )?;
                        }
                    }
                    let _ = writeln!(out, "{pad}        }}");
                    let _ = writeln!(out, "{pad}    }}");
                    if is_bottom {
                        let _ = writeln!(
                            out,
                            "{pad}    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)"
                        );
                    }
                    Ok(())
                };

                // OS-native edge: macOS uses TabView for :top, iOS uses TabView for :bottom.
                // Opposite edge uses native Picker(.segmented) + active body.
                if is_bottom {
                    let _ = writeln!(out, "{pad}    #if os(iOS)");
                    emit_native_tab_view(out, loop_counter)?;
                    let _ = writeln!(out, "{pad}    #else");
                    let _ = writeln!(out, "{pad}    VStack(alignment: .leading, spacing: 0) {{");
                    emit_tab_body(out, loop_counter)?;
                    let _ = writeln!(out, "{pad}        Divider()");
                    emit_segmented_tab_picker(out)?;
                    let _ = writeln!(out, "{pad}    }}");
                    let _ = writeln!(out, "{pad}    #endif");
                } else {
                    let _ = writeln!(out, "{pad}    #if os(macOS)");
                    emit_native_tab_view(out, loop_counter)?;
                    let _ = writeln!(out, "{pad}    #else");
                    let _ = writeln!(out, "{pad}    VStack(alignment: .leading, spacing: 0) {{");
                    emit_segmented_tab_picker(out)?;
                    emit_tab_body(out, loop_counter)?;
                    let _ = writeln!(out, "{pad}    }}");
                    let _ = writeln!(out, "{pad}    #endif");
                }
            } else {
                let _ = writeln!(out, "{pad}    EmptyView()");
            }
            let _ = writeln!(out, "{pad}}}");
            emit_swift_padding_modifiers(out, ctx, node, env, &pad, None)?;
            emit_frame_modifier(out, ctx, node, env, &pad, is_root)?;
            emit_background_modifiers(out, ctx, node, env, &pad)?;
            emit_clip_shape_modifier(out, ctx, node, env, &pad, false, "0")?;
            emit_shadow_modifier(out, ctx, node, env, &pad, "0")?;
            emit_border_overlay(out, ctx, node, env, &pad, "0")?;
            emit_swift_layout_direction_modifier(out, ctx, node, env, &pad)?;
            emit_swift_margin_modifiers(out, ctx, node, env, &pad)?;
            let _ = writeln!(out, "{pad}.id({view_id_expr})");
            emit_anim(out, &pad)?;
        }
        ViewKind::RadioGroup => {
            let bind_prop = node.prop("bind").ok_or_else(|| {
                CompileError::Internal("radio-group node missing :bind".to_string())
            })?;
            let (_raw, state_ref, binding_expr) =
                emit_swift_state_bind(ctx, bind_prop, "radio-group")?;
            let opt_nodes = option_children(node);
            let has_rich_options = opt_nodes.iter().any(|o| !o.children.is_empty());
            let is_horizontal = prop_keyword(node, "direction") == Some("horizontal");
            let gap = match node.prop("gap") {
                Some(p) => emit_dimension_prop(ctx, &p.value, env)?,
                None => "8".to_string(),
            };
            let has_accent = node_has_prop_or_state(node, "accent");
            let accent = emit_stateful_color_prop(ctx, node, "accent", env, "Color.accentColor")?;
            let fg = emit_stateful_color_prop(ctx, node, "color", env, "Color.primary")?;
            let size = match node.prop("size") {
                Some(p) => emit_dimension_prop(ctx, &p.value, env)?,
                None => "16".to_string(),
            };
            let font_expr = emit_font_expr(node, &size, "regular");
            let change_targets = ctx
                .screen
                .map(|screen| {
                    refinel_core::collect_animation_trigger_targets(&screen.view, "change", node_id)
                })
                .unwrap_or_default();
            let change_action = node.prop("on-change").and_then(|c| match &c.value {
                PropValue::ActionCall { name, args } => Some((name.as_str(), args.as_slice())),
                _ => None,
            });
            let foreach_ctor = if swift_shadows_type(app, "ForEach") {
                "SwiftUI.ForEach"
            } else {
                "ForEach"
            };
            let group_ctor = if swift_shadows_type(app, "Group") {
                "SwiftUI.Group"
            } else {
                "Group"
            };
            let child_ctx = EmitCtx {
                parent_flex_axis: None,
                ..*ctx
            };
            let stack_open = if is_horizontal {
                format!("HStack(alignment: .center, spacing: {gap})")
            } else {
                format!("VStack(alignment: .leading, spacing: {gap})")
            };

            if has_rich_options {
                let opt_vals = collect_option_values_and_disabled(&opt_nodes, ctx, env)?;
                let _ = writeln!(out, "{pad}{stack_open} {{");
                for (idx, opt) in opt_nodes.iter().enumerate() {
                    let (val_lit, dis_expr) = &opt_vals[idx];
                    let sel_expr = format!("({state_ref} == {val_lit})");
                    let _ = writeln!(out, "{pad}    Button(action: {{");
                    let _ = writeln!(out, "{pad}        if {state_ref} != {val_lit} {{");
                    let _ = writeln!(out, "{pad}            {state_ref} = {val_lit}");
                    if let Some((name, args)) = change_action {
                        emit_swift_single_action_call(
                            out,
                            name,
                            args,
                            actions,
                            env,
                            ctx,
                            indent + 3,
                        )?;
                    }
                    for target in &change_targets {
                        let _ = writeln!(
                            out,
                            "{pad}            __refinelMotionReplay[{}, default: 0] += 1",
                            swift_string_literal(target)
                        );
                    }
                    let _ = writeln!(out, "{pad}        }}");
                    let _ = writeln!(out, "{pad}    }}) {{");
                    let _ = writeln!(out, "{pad}        HStack(spacing: 8) {{");
                    let _ = writeln!(out, "{pad}            ZStack {{");
                    let _ = writeln!(
                        out,
                        "{pad}                Circle().strokeBorder({sel_expr} ? {accent} : ({fg}).opacity(0.45), lineWidth: 2).frame(width: 20, height: 20)"
                    );
                    let _ = writeln!(out, "{pad}                if {sel_expr} {{");
                    let _ = writeln!(
                        out,
                        "{pad}                    Circle().fill({accent}).frame(width: 10, height: 10)"
                    );
                    let _ = writeln!(out, "{pad}                }}");
                    let _ = writeln!(out, "{pad}            }}");
                    emit_swift_option_content(
                        out,
                        &child_ctx,
                        opt,
                        node,
                        &size,
                        &font_expr,
                        &fg,
                        env,
                        actions,
                        indent + 3,
                        loop_counter,
                        loop_entries,
                    )?;
                    let _ = writeln!(out, "{pad}        }}");
                    let _ = writeln!(out, "{pad}        .contentShape(Rectangle())");
                    let _ = writeln!(out, "{pad}    }}");
                    let _ = writeln!(out, "{pad}    .buttonStyle(.plain)");
                    if let Some(dis) = dis_expr {
                        let _ = writeln!(out, "{pad}    .disabled({dis})");
                    }
                    let _ = writeln!(
                        out,
                        "{pad}    .accessibilityAddTraits({sel_expr} ? [.isButton, .isSelected] : .isButton)"
                    );
                }
                let _ = writeln!(out, "{pad}}}");
            } else if !opt_nodes.is_empty() {
                let opt_vals = collect_option_values_and_disabled(&opt_nodes, ctx, env)?;
                let rg_binding = emit_guarded_selection_binding(
                    &state_ref,
                    &binding_expr,
                    &opt_vals,
                    change_action,
                    &change_targets,
                    ctx,
                    actions,
                    env,
                    indent + 1,
                )?;
                let _ = writeln!(out, "{pad}{group_ctor} {{");
                let _ = writeln!(out, "{pad}    #if os(macOS)");
                let _ = writeln!(out, "{pad}    Picker(\"\", selection: {rg_binding}) {{");
                for (idx, opt) in opt_nodes.iter().enumerate() {
                    let (val_lit, dis_expr) = &opt_vals[idx];
                    let item = emit_swift_picker_item_label(opt, val_lit, &size, ctx, env)?;
                    if let Some(dis) = dis_expr {
                        let _ = writeln!(out, "{pad}        {item}.tag({val_lit}).disabled({dis})");
                    } else {
                        let _ = writeln!(out, "{pad}        {item}.tag({val_lit})");
                    }
                }
                let _ = writeln!(out, "{pad}    }}");
                let _ = writeln!(out, "{pad}    .pickerStyle(.radioGroup)");
                if is_horizontal {
                    let _ = writeln!(out, "{pad}    .horizontalRadioGroupLayout()");
                }
                let _ = writeln!(out, "{pad}    .labelsHidden()");
                if has_accent {
                    let _ = writeln!(out, "{pad}    .tint({accent})");
                }
                let _ = writeln!(out, "{pad}    #else");
                let _ = writeln!(out, "{pad}    {stack_open} {{");
                for (idx, opt) in opt_nodes.iter().enumerate() {
                    let (val_lit, dis_expr) = &opt_vals[idx];
                    let sel_expr = format!("({state_ref} == {val_lit})");
                    let _ = writeln!(out, "{pad}        Button(action: {{");
                    let _ = writeln!(out, "{pad}            if {state_ref} != {val_lit} {{");
                    let _ = writeln!(out, "{pad}                {state_ref} = {val_lit}");
                    if let Some((name, args)) = change_action {
                        emit_swift_single_action_call(
                            out,
                            name,
                            args,
                            actions,
                            env,
                            ctx,
                            indent + 4,
                        )?;
                    }
                    for target in &change_targets {
                        let _ = writeln!(
                            out,
                            "{pad}                __refinelMotionReplay[{}, default: 0] += 1",
                            swift_string_literal(target)
                        );
                    }
                    let _ = writeln!(out, "{pad}            }}");
                    let _ = writeln!(out, "{pad}        }}) {{");
                    let _ = writeln!(out, "{pad}            HStack(spacing: 8) {{");
                    let _ = writeln!(out, "{pad}                ZStack {{");
                    let _ = writeln!(
                        out,
                        "{pad}                    Circle().strokeBorder({sel_expr} ? {accent} : ({fg}).opacity(0.45), lineWidth: 2).frame(width: 20, height: 20)"
                    );
                    let _ = writeln!(out, "{pad}                    if {sel_expr} {{");
                    let _ = writeln!(
                        out,
                        "{pad}                        Circle().fill({accent}).frame(width: 10, height: 10)"
                    );
                    let _ = writeln!(out, "{pad}                    }}");
                    let _ = writeln!(out, "{pad}                }}");
                    emit_swift_option_content(
                        out,
                        &child_ctx,
                        opt,
                        node,
                        &size,
                        &font_expr,
                        &fg,
                        env,
                        actions,
                        indent + 4,
                        loop_counter,
                        loop_entries,
                    )?;
                    let _ = writeln!(out, "{pad}            }}");
                    let _ = writeln!(out, "{pad}            .contentShape(Rectangle())");
                    let _ = writeln!(out, "{pad}        }}");
                    let _ = writeln!(out, "{pad}        .buttonStyle(.plain)");
                    if let Some(dis) = dis_expr {
                        let _ = writeln!(out, "{pad}        .disabled({dis})");
                    }
                    let _ = writeln!(
                        out,
                        "{pad}        .accessibilityAddTraits({sel_expr} ? [.isButton, .isSelected] : .isButton)"
                    );
                }
                let _ = writeln!(out, "{pad}    }}");
                let _ = writeln!(out, "{pad}    #endif");
                let _ = writeln!(out, "{pad}}}");
            } else {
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
                let rg_binding = emit_guarded_selection_binding(
                    &state_ref,
                    &binding_expr,
                    &[],
                    change_action,
                    &change_targets,
                    ctx,
                    actions,
                    env,
                    indent + 1,
                )?;
                let _ = writeln!(out, "{pad}{group_ctor} {{");
                let _ = writeln!(out, "{pad}    #if os(macOS)");
                let _ = writeln!(out, "{pad}    Picker(\"\", selection: {rg_binding}) {{");
                let _ = writeln!(
                    out,
                    "{pad}        {foreach_ctor}(Array(({options_expr}).enumerated()), id: \\.offset) {{ _, __option in"
                );
                let _ = writeln!(out, "{pad}            Text(__option).tag(__option)");
                let _ = writeln!(out, "{pad}        }}");
                let _ = writeln!(out, "{pad}    }}");
                let _ = writeln!(out, "{pad}    .pickerStyle(.radioGroup)");
                if is_horizontal {
                    let _ = writeln!(out, "{pad}    .horizontalRadioGroupLayout()");
                }
                let _ = writeln!(out, "{pad}    .labelsHidden()");
                if has_accent {
                    let _ = writeln!(out, "{pad}    .tint({accent})");
                }
                let _ = writeln!(out, "{pad}    #else");
                let _ = writeln!(out, "{pad}    {stack_open} {{");
                let _ = writeln!(
                    out,
                    "{pad}        {foreach_ctor}(Array(({options_expr}).enumerated()), id: \\.offset) {{ _, __option in"
                );
                let _ = writeln!(out, "{pad}            let __selected = ({state_ref} == __option)");
                let _ = writeln!(out, "{pad}            Button(action: {{");
                let _ = writeln!(out, "{pad}                if {state_ref} != __option {{");
                let _ = writeln!(out, "{pad}                    {state_ref} = __option");
                if let Some((name, args)) = change_action {
                    emit_swift_single_action_call(
                        out,
                        name,
                        args,
                        actions,
                        env,
                        ctx,
                        indent + 5,
                    )?;
                }
                for target in &change_targets {
                    let _ = writeln!(
                        out,
                        "{pad}                    __refinelMotionReplay[{}, default: 0] += 1",
                        swift_string_literal(target)
                    );
                }
                let _ = writeln!(out, "{pad}                }}");
                let _ = writeln!(out, "{pad}            }}) {{");
                let _ = writeln!(out, "{pad}                HStack(spacing: 8) {{");
                let _ = writeln!(out, "{pad}                    ZStack {{");
                let _ = writeln!(
                    out,
                    "{pad}                        Circle().strokeBorder(__selected ? {accent} : ({fg}).opacity(0.45), lineWidth: 2).frame(width: 20, height: 20)"
                );
                let _ = writeln!(out, "{pad}                        if __selected {{");
                let _ = writeln!(
                    out,
                    "{pad}                            Circle().fill({accent}).frame(width: 10, height: 10)"
                );
                let _ = writeln!(out, "{pad}                        }}");
                let _ = writeln!(out, "{pad}                    }}");
                let _ = writeln!(
                    out,
                    "{pad}                    Text(__option).font({font_expr}).foregroundStyle({fg})"
                );
                let _ = writeln!(out, "{pad}                }}");
                let _ = writeln!(out, "{pad}                .contentShape(Rectangle())");
                let _ = writeln!(out, "{pad}            }}");
                let _ = writeln!(out, "{pad}            .buttonStyle(.plain)");
                let _ = writeln!(
                    out,
                    "{pad}            .accessibilityAddTraits(__selected ? [.isButton, .isSelected] : .isButton)"
                );
                let _ = writeln!(out, "{pad}        }}");
                let _ = writeln!(out, "{pad}    }}");
                let _ = writeln!(out, "{pad}    #endif");
                let _ = writeln!(out, "{pad}}}");
            }
            emit_swift_disabled_modifier(out, ctx, node, env, &pad)?;
            emit_swift_padding_modifiers(out, ctx, node, env, &pad, None)?;
            emit_frame_modifier(out, ctx, node, env, &pad, is_root)?;
            emit_background_modifiers(out, ctx, node, env, &pad)?;
            emit_clip_shape_modifier(out, ctx, node, env, &pad, false, "0")?;
            emit_shadow_modifier(out, ctx, node, env, &pad, "0")?;
            emit_border_overlay(out, ctx, node, env, &pad, "0")?;
            emit_swift_margin_modifiers(out, ctx, node, env, &pad)?;
            let _ = writeln!(out, "{pad}.id({view_id_expr})");
            emit_anim(out, &pad)?;
        }
        ViewKind::Disclosure => {
            let bind_prop = node.prop("bind").ok_or_else(|| {
                CompileError::Internal("disclosure node missing :bind".to_string())
            })?;
            let (_raw, state_ref, binding_expr) =
                emit_swift_state_bind(ctx, bind_prop, "disclosure")?;
            let label_expr = match node.prop("label") {
                Some(p) => emit_string_prop(ctx, &p.value, env)?,
                None => "\"\"".to_string(),
            };
            let gap = match node.prop("gap") {
                Some(p) => emit_dimension_prop(ctx, &p.value, env)?,
                None => "8".to_string(),
            };
            let fg = emit_stateful_color_prop(ctx, node, "color", env, "Color.primary")?;
            let has_accent = node_has_prop_or_state(node, "accent");
            let chevron_color = emit_stateful_color_prop(ctx, node, "accent", env, "Color.accentColor")?;
            let size = match node.prop("size") {
                Some(p) => emit_dimension_prop(ctx, &p.value, env)?,
                None => "16".to_string(),
            };
            let font_expr = emit_font_expr(node, &size, "medium");
            let change_targets = ctx
                .screen
                .map(|screen| {
                    refinel_core::collect_animation_trigger_targets(&screen.view, "change", node_id)
                })
                .unwrap_or_default();
            let change_action = node.prop("on-change").and_then(|c| match &c.value {
                PropValue::ActionCall { name, args } => Some((name.as_str(), args.as_slice())),
                _ => None,
            });
            let child_ctx = EmitCtx {
                parent_flex_axis: None,
                ..*ctx
            };
            let header_node = node
                .children
                .iter()
                .find(|c| c.kind == ViewKind::DisclosureHeader);
            let body_children: Vec<&ViewNode> = node
                .children
                .iter()
                .filter(|c| c.kind != ViewKind::DisclosureHeader)
                .collect();

            let disc_binding = if change_action.is_some() || !change_targets.is_empty() {
                let mut b = format!(
                    "Binding<Bool>(get: {{ {state_ref} }}, set: {{ __new in\n{pad}    if {state_ref} != __new {{\n{pad}        {state_ref} = __new\n"
                );
                if let Some((name, args)) = change_action {
                    emit_swift_single_action_call(&mut b, name, args, actions, env, ctx, indent + 2)?;
                }
                for target in &change_targets {
                    let _ = writeln!(
                        b,
                        "{pad}        __refinelMotionReplay[{}, default: 0] += 1",
                        swift_string_literal(target)
                    );
                }
                let _ = write!(b, "{pad}    }}\n{pad}}})");
                b
            } else {
                binding_expr
            };

            let _ = writeln!(out, "{pad}DisclosureGroup(isExpanded: {disc_binding}) {{");
            let _ = writeln!(out, "{pad}    VStack(alignment: .leading, spacing: {gap}) {{");
            for child in &body_children {
                emit_view_node(
                    out,
                    &child_ctx,
                    child,
                    env,
                    actions,
                    indent + 2,
                    false,
                    loop_counter,
                    loop_entries,
                )?;
            }
            let _ = writeln!(out, "{pad}    }}");
            emit_swift_child_transition_animations(
                out,
                &child_ctx,
                &body_children,
                env,
                &format!("{pad}    "),
            )?;
            let _ = writeln!(out, "{pad}    .padding(.top, {gap})");
            let _ = writeln!(out, "{pad}    .frame(maxWidth: .infinity, alignment: .leading)");
            let _ = writeln!(out, "{pad}}} label: {{");
            if let Some(hdr) = header_node {
                let hdr_gap = match hdr.prop("gap") {
                    Some(p) => emit_dimension_prop(ctx, &p.value, env)?,
                    None => "8".to_string(),
                };
                let hdr_align = swift_vertical_alignment(
                    AlignAnchor::from_keyword_for_kind(ViewKind::HStack, prop_keyword(hdr, "align"))
                        .vertical,
                );
                let _ = writeln!(
                    out,
                    "{pad}    HStack(alignment: {hdr_align}, spacing: {hdr_gap}) {{"
                );
                for child in &hdr.children {
                    emit_view_node(
                        out,
                        &child_ctx,
                        child,
                        env,
                        actions,
                        indent + 2,
                        false,
                        loop_counter,
                        loop_entries,
                    )?;
                }
                let _ = writeln!(out, "{pad}    }}");
                if hdr.prop("font").is_some()
                    || hdr.prop("weight").is_some()
                    || hdr.prop("size").is_some()
                {
                    let h_size = match hdr.prop("size") {
                        Some(p) => emit_dimension_prop(ctx, &p.value, env)?,
                        None => size.clone(),
                    };
                    let h_font = emit_font_expr(hdr, &h_size, "medium");
                    let _ = writeln!(out, "{pad}    .font({h_font})");
                }
                if node_has_prop_or_state(hdr, "color") {
                    let h_fg = emit_stateful_color_prop(ctx, hdr, "color", env, "Color.primary")?;
                    let _ = writeln!(out, "{pad}    .foregroundStyle({h_fg})");
                }
                emit_swift_padding_modifiers(out, ctx, hdr, env, &format!("{pad}    "), None)?;
                emit_background_modifiers(out, ctx, hdr, env, &format!("{pad}    "))?;
                emit_clip_shape_modifier(out, ctx, hdr, env, &format!("{pad}    "), false, "0")?;
                emit_swift_layout_direction_modifier(out, ctx, hdr, env, &format!("{pad}    "))?;
            } else {
                let _ = writeln!(out, "{pad}    HStack(spacing: 8) {{");
                if let Some(icon_name) = prop_icon(node) {
                    let icon_expr = swift_icon_expr_with_color(icon_name, "16", &fg);
                    let _ = writeln!(out, "{pad}        {icon_expr}.foregroundStyle({fg})");
                }
                let disc_label_expr =
                    apply_swift_text_transform(ctx, node, env, label_expr.clone())?;
                let _ = writeln!(
                    out,
                    "{pad}        Text({disc_label_expr}).font({font_expr}).foregroundStyle({fg})"
                );
                let _ = writeln!(out, "{pad}    }}");
            }
            let _ = writeln!(out, "{pad}}}");
            if has_accent || header_node.is_some_and(|h| node_has_prop_or_state(h, "accent")) {
                let tint = if header_node.is_some_and(|h| node_has_prop_or_state(h, "accent")) {
                    let hdr = header_node.unwrap();
                    emit_stateful_color_prop(ctx, hdr, "accent", env, "Color.accentColor")?
                } else {
                    chevron_color
                };
                let _ = writeln!(out, "{pad}.tint({tint})");
            }
            emit_swift_disabled_modifier(out, ctx, node, env, &pad)?;
            emit_swift_padding_modifiers(out, ctx, node, env, &pad, None)?;
            emit_frame_modifier(out, ctx, node, env, &pad, is_root)?;
            emit_background_modifiers(out, ctx, node, env, &pad)?;
            emit_clip_shape_modifier(out, ctx, node, env, &pad, false, "0")?;
            emit_shadow_modifier(out, ctx, node, env, &pad, "0")?;
            emit_border_overlay(out, ctx, node, env, &pad, "0")?;
            emit_swift_layout_direction_modifier(out, ctx, node, env, &pad)?;
            emit_swift_margin_modifiers(out, ctx, node, env, &pad)?;
            let _ = writeln!(out, "{pad}.id({view_id_expr})");
            emit_anim(out, &pad)?;
        }
        ViewKind::Link => {
            let has_children = !node.children.is_empty();
            let url_prop = node.prop("url").ok_or_else(|| {
                CompileError::Internal("link node missing :url".to_string())
            })?;
            let url_expr = emit_string_prop(ctx, &url_prop.value, env)?;
            let label_prop = node.prop("label");
            let label_expr = match label_prop {
                Some(lp) => Some(apply_swift_text_transform(
                    ctx,
                    node,
                    env,
                    emit_string_prop(ctx, &lp.value, env)?,
                )?),
                None => None,
            };
            let size = match node.prop("size") {
                Some(p) => emit_dimension_prop(ctx, &p.value, env)?,
                None => "16".to_string(),
            };
            let font_expr = emit_font_expr(node, &size, "regular");
            let fg = emit_stateful_color_prop(ctx, node, "color", env, "Color.accentColor")?;
            let group_ctor = if swift_shadows_type(app, "Group") {
                "SwiftUI.Group"
            } else {
                "Group"
            };
            let mod_pad = format!("{pad}    ");
            let child_ctx = EmitCtx {
                parent_flex_axis: None,
                ..*ctx
            };
            let emit_link_content =
                |out: &mut String, inner_pad: &str, loop_counter: &mut usize| -> Result<(), CompileError> {
                    if has_children {
                        emit_swift_inline_children(
                            out,
                            &child_ctx,
                            &node.children,
                            env,
                            actions,
                            inner_pad.len() / 4,
                            loop_counter,
                            loop_entries,
                        )?;
                        return Ok(());
                    }
                    let inner_mod_pad = format!("{inner_pad}    ");
                    if let Some(icon_name) = prop_icon(node) {
                        let icon_expr = swift_icon_expr_with_color(icon_name, &size, &fg);
                        match (&label_prop.map(|p| &p.value), &label_expr) {
                            (None, _)
                            | (Some(PropValue::Literal(LiteralValue::Str(_))), Some(_))
                                if matches!(
                                    label_prop.map(|p| &p.value),
                                    None | Some(PropValue::Literal(LiteralValue::Str(_)))
                                ) && label_prop
                                    .and_then(|p| match &p.value {
                                        PropValue::Literal(LiteralValue::Str(s)) => {
                                            Some(s.is_empty())
                                        }
                                        _ => None,
                                    })
                                    .unwrap_or(true) =>
                            {
                                let _ = writeln!(out, "{inner_pad}{icon_expr}");
                            }
                            (Some(PropValue::Literal(_)), Some(lbl)) => {
                                let _ = writeln!(out, "{inner_pad}HStack(spacing: 6) {{");
                                let _ = writeln!(out, "{inner_mod_pad}{icon_expr}");
                                let _ = writeln!(out, "{inner_mod_pad}Text({lbl})");
                                let _ = writeln!(out, "{inner_pad}}}");
                            }
                            (_, Some(lbl)) => {
                                let _ = writeln!(out, "{inner_pad}HStack(spacing: 6) {{");
                                let _ = writeln!(
                                    out,
                                    "{inner_mod_pad}let __refinelLinkLabel = {lbl}"
                                );
                                let _ = writeln!(out, "{inner_mod_pad}{icon_expr}");
                                let _ = writeln!(
                                    out,
                                    "{inner_mod_pad}if !__refinelLinkLabel.isEmpty {{"
                                );
                                let _ =
                                    writeln!(out, "{inner_mod_pad}    Text(__refinelLinkLabel)");
                                let _ = writeln!(out, "{inner_mod_pad}}}");
                                let _ = writeln!(out, "{inner_pad}}}");
                            }
                            _ => {
                                let _ = writeln!(out, "{inner_pad}{icon_expr}");
                            }
                        }
                    } else if let Some(lbl) = &label_expr {
                        let _ = writeln!(out, "{inner_pad}Text({lbl})");
                    } else {
                        let _ = writeln!(out, "{inner_pad}Text({url_expr})");
                    }
                    let _ = writeln!(out, "{inner_mod_pad}.font({font_expr})");
                    let _ = writeln!(out, "{inner_mod_pad}.foregroundStyle({fg})");
                    emit_swift_typography_modifiers(out, ctx, node, env, &inner_mod_pad, &size)?;
                    Ok(())
                };
            let _ = writeln!(out, "{pad}{group_ctor} {{");
            let _ = writeln!(
                out,
                "{pad}    if let __url = RefinelExternalURL.validated({url_expr}) {{"
            );
            let _ = writeln!(out, "{pad}        Link(destination: __url) {{");
            emit_link_content(out, &format!("{pad}            "), loop_counter)?;
            let _ = writeln!(out, "{pad}        }}");
            let _ = writeln!(out, "{pad}    }} else {{");
            emit_link_content(out, &format!("{pad}        "), loop_counter)?;
            let _ = writeln!(out, "{pad}    }}");
            let _ = writeln!(out, "{pad}}}");
            emit_swift_disabled_modifier(out, ctx, node, env, &mod_pad)?;
            emit_swift_padding_modifiers(out, ctx, node, env, &mod_pad, None)?;
            emit_frame_modifier(out, ctx, node, env, &mod_pad, is_root)?;
            emit_background_modifiers(out, ctx, node, env, &mod_pad)?;
            emit_clip_shape_modifier(out, ctx, node, env, &mod_pad, false, "0")?;
            emit_shadow_modifier(out, ctx, node, env, &mod_pad, "0")?;
            emit_border_overlay(out, ctx, node, env, &mod_pad, "0")?;
            emit_swift_margin_modifiers(out, ctx, node, env, &mod_pad)?;
            let _ = writeln!(out, "{mod_pad}.id({view_id_expr})");
            emit_anim(out, &mod_pad)?;
        }
        ViewKind::Icon => {
            let icon_name = prop_icon(node).ok_or_else(|| {
                CompileError::Internal("icon node missing :icon".to_string())
            })?;
            let size = emit_stateful_dimension_prop(ctx, node, "size", env, "24")?;
            let fg = emit_stateful_color_prop(ctx, node, "color", env, ".primary")?;
            let icon_expr = swift_vector_icon_expr(icon_name, &size, &fg);
            let _ = writeln!(out, "{pad}{icon_expr}");
            let mod_pad = format!("{pad}    ");
            if node_has_prop_or_state(node, "color") {
                let _ = writeln!(out, "{mod_pad}.foregroundStyle({fg})");
            }
            emit_swift_padding_modifiers(out, ctx, node, env, &mod_pad, None)?;
            emit_frame_modifier(out, ctx, node, env, &mod_pad, is_root)?;
            emit_background_modifiers(out, ctx, node, env, &mod_pad)?;
            emit_clip_shape_modifier(out, ctx, node, env, &mod_pad, false, "0")?;
            emit_shadow_modifier(out, ctx, node, env, &mod_pad, "0")?;
            emit_border_overlay(out, ctx, node, env, &mod_pad, "0")?;
            emit_swift_gesture_modifiers(
                out,
                ctx,
                node,
                env,
                actions,
                node_id,
                &mod_pad,
                indent + 1,
                true,
            )?;
            emit_swift_margin_modifiers(out, ctx, node, env, &mod_pad)?;
            let _ = writeln!(out, "{mod_pad}.id({view_id_expr})");
            emit_anim(out, &mod_pad)?;
        }
    }

    Ok(())
}

fn option_children(node: &ViewNode) -> Vec<&ViewNode> {
    node.children
        .iter()
        .filter(|c| c.kind == ViewKind::Option)
        .collect()
}

fn collect_option_values_and_disabled(
    options: &[&ViewNode],
    ctx: &EmitCtx<'_>,
    env: &HashMap<&str, ValueType>,
) -> Result<Vec<(String, Option<String>)>, CompileError> {
    let mut out = Vec::with_capacity(options.len());
    for opt in options {
        let val_str = match opt.prop("value").map(|p| &p.value) {
            Some(PropValue::Literal(LiteralValue::Str(s))) => s.clone(),
            _ => String::new(),
        };
        let dis_expr = if let Some(p) = opt.prop("disabled") {
            match &p.value {
                PropValue::Literal(LiteralValue::Bool(false)) => None,
                PropValue::Literal(LiteralValue::Bool(true)) => Some("true".to_string()),
                _ => Some(emit_stateful_bool_prop(ctx, opt, "disabled", env, false)?),
            }
        } else {
            None
        };
        out.push((swift_string_literal(&val_str), dis_expr));
    }
    Ok(out)
}

fn emit_option_summary_label(
    opt: &ViewNode,
    val_lit: &str,
    ctx: &EmitCtx<'_>,
    env: &HashMap<&str, ValueType>,
) -> Result<String, CompileError> {
    let raw = match opt.prop("label") {
        Some(p) => emit_string_prop(ctx, &p.value, env)?,
        None => val_lit.to_string(),
    };
    apply_swift_text_transform(ctx, opt, env, raw)
}

#[allow(clippy::too_many_arguments)]
fn emit_guarded_selection_binding(
    state_ref: &str,
    raw_binding_expr: &str,
    opt_vals: &[(String, Option<String>)],
    change_action: Option<(&str, &[Expr])>,
    change_targets: &[String],
    ctx: &EmitCtx<'_>,
    actions: &HashMap<&str, &ActionDecl>,
    env: &HashMap<&str, ValueType>,
    indent: usize,
) -> Result<String, CompileError> {
    let guard_terms: Vec<String> = opt_vals
        .iter()
        .filter_map(|(val_lit, dis)| match dis.as_deref() {
            None => None,
            Some("true") => Some(format!("__next == {val_lit}")),
            Some(expr) => Some(format!("(__next == {val_lit} && ({expr}))")),
        })
        .collect();
    if guard_terms.is_empty() && change_action.is_none() && change_targets.is_empty() {
        return Ok(raw_binding_expr.to_string());
    }
    let pad = "    ".repeat(indent);
    let mut b = format!("Binding<String>(get: {{ {state_ref} }}, set: {{ __next in\n");
    if !guard_terms.is_empty() {
        let _ = writeln!(b, "{pad}    if {} {{ return }}", guard_terms.join(" || "));
    }
    let _ = writeln!(b, "{pad}    if {state_ref} != __next {{");
    let _ = writeln!(b, "{pad}        {state_ref} = __next");
    if let Some((name, args)) = change_action {
        emit_swift_single_action_call(&mut b, name, args, actions, env, ctx, indent + 2)?;
    }
    for target in change_targets {
        let _ = writeln!(
            b,
            "{pad}        __refinelMotionReplay[{}, default: 0] += 1",
            swift_string_literal(target)
        );
    }
    let _ = write!(b, "{pad}    }}\n{pad}}})");
    Ok(b)
}

#[allow(clippy::too_many_arguments)]
fn emit_swift_inline_children(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    children: &[ViewNode],
    env: &HashMap<&str, ValueType>,
    actions: &HashMap<&str, &ActionDecl>,
    indent: usize,
    loop_counter: &mut usize,
    loop_entries: &[String],
) -> Result<(), CompileError> {
    let pad = "    ".repeat(indent);
    if children.len() == 1 {
        emit_view_node(
            out,
            ctx,
            &children[0],
            env,
            actions,
            indent,
            false,
            loop_counter,
            loop_entries,
        )?;
    } else {
        let _ = writeln!(out, "{pad}HStack(spacing: 0) {{");
        for child in children {
            emit_view_node(
                out,
                ctx,
                child,
                env,
                actions,
                indent + 1,
                false,
                loop_counter,
                loop_entries,
            )?;
        }
        let _ = writeln!(out, "{pad}}}");
    }
    Ok(())
}

fn emit_swift_tab_item_label(
    out: &mut String,
    tab: &ViewNode,
    val_lit: &str,
    ctx: &EmitCtx<'_>,
    env: &HashMap<&str, ValueType>,
    pad: &str,
) -> Result<(), CompileError> {
    let item = emit_swift_picker_item_label(tab, val_lit, "16", ctx, env)?;
    let _ = writeln!(out, "{pad}{item}");
    Ok(())
}

fn emit_swift_picker_item_label(
    item: &ViewNode,
    val_lit: &str,
    icon_size: &str,
    ctx: &EmitCtx<'_>,
    env: &HashMap<&str, ValueType>,
) -> Result<String, CompileError> {
    let has_label = item.prop("label").is_some();
    if let Some(icon_name) = prop_icon(item) {
        if has_label {
            let label_expr = emit_option_summary_label(item, val_lit, ctx, env)?;
            if let Some(sf) = swift_known_sf_symbol(icon_name) {
                Ok(format!(
                    "Label({label_expr}, systemImage: {})",
                    swift_string_literal(sf)
                ))
            } else {
                let icon_expr = swift_icon_expr(icon_name, icon_size);
                Ok(format!(
                    "Label {{ Text({label_expr}) }} icon: {{ {icon_expr} }}"
                ))
            }
        } else {
            Ok(swift_icon_expr(icon_name, icon_size))
        }
    } else {
        let label_expr = emit_option_summary_label(item, val_lit, ctx, env)?;
        Ok(format!("Text({label_expr})"))
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_swift_option_content(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    opt: &ViewNode,
    parent: &ViewNode,
    parent_size: &str,
    parent_font: &str,
    parent_fg: &str,
    env: &HashMap<&str, ValueType>,
    actions: &HashMap<&str, &ActionDecl>,
    indent: usize,
    loop_counter: &mut usize,
    loop_entries: &[String],
) -> Result<(), CompileError> {
    if !opt.children.is_empty() {
        return emit_swift_inline_children(
            out,
            ctx,
            &opt.children,
            env,
            actions,
            indent,
            loop_counter,
            loop_entries,
        );
    }
    let pad = "    ".repeat(indent);
    let opt_size = match opt.prop("size") {
        Some(p) => emit_dimension_prop(ctx, &p.value, env)?,
        None => parent_size.to_string(),
    };
    let opt_font = if opt.prop("font").is_some()
        || opt.prop("weight").is_some()
        || opt.prop("size").is_some()
    {
        let weight_node = if opt.prop("weight").is_some() {
            opt
        } else {
            parent
        };
        let default_weight = prop_keyword(weight_node, "weight").unwrap_or("regular");
        if opt.prop("font").is_some() {
            emit_font_expr(opt, &opt_size, default_weight)
        } else {
            emit_font_expr(parent, &opt_size, default_weight)
        }
    } else {
        parent_font.to_string()
    };
    let opt_fg = if node_has_prop_or_state(opt, "color") {
        emit_stateful_color_prop(ctx, opt, "color", env, "Color.primary")?
    } else {
        parent_fg.to_string()
    };
    let has_opt_style = opt.prop("font").is_some()
        || opt.prop("weight").is_some()
        || opt.prop("size").is_some()
        || node_has_prop_or_state(opt, "color");
    if let Some(icon_name) = prop_icon(opt) {
        let icon_expr = swift_icon_expr_with_color(icon_name, &opt_size, &opt_fg);
        let _ = writeln!(out, "{pad}{icon_expr}");
    }
    if let Some(lp) = opt.prop("label") {
        let raw_label = emit_string_prop(ctx, &lp.value, env)?;
        let label_expr = if node_has_prop_or_state(opt, "text-transform") {
            apply_swift_text_transform(ctx, opt, env, raw_label)?
        } else {
            apply_swift_text_transform(ctx, parent, env, raw_label)?
        };
        if has_opt_style {
            let _ = writeln!(
                out,
                "{pad}Text({label_expr}).font({opt_font}).foregroundStyle({opt_fg})"
            );
        } else {
            let _ = writeln!(
                out,
                "{pad}Text({label_expr}).font({parent_font}).foregroundStyle({parent_fg})"
            );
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
    children: &[&ViewNode],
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

fn emit_swift_state_bind<'a>(
    ctx: &EmitCtx<'_>,
    bind_prop: &'a refinel_core::ast::PropEntry,
    view_name: &str,
) -> Result<(&'a str, String, String), CompileError> {
    match &bind_prop.value {
        PropValue::StateBind { name } => {
            let ident = swift_ident(name);
            let is_shared = ctx
                .screen
                .is_none_or(|s| s.states.iter().all(|st| st.name != *name))
                && ctx.app.find_state(name).is_some();
            let state_ref = if is_shared {
                format!("refinelStore.{ident}")
            } else {
                ident.clone()
            };
            let binding_expr = if is_shared {
                format!("$refinelStore.{ident}")
            } else {
                format!("${ident}")
            };
            Ok((name.as_str(), state_ref, binding_expr))
        }
        _ => Err(CompileError::Internal(format!(
            "{view_name} :bind must be a state binding"
        ))),
    }
}

fn emit_swift_disabled_modifier(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    pad: &str,
) -> Result<(), CompileError> {
    if node_has_prop_or_state(node, "disabled") {
        let disabled_expr = emit_stateful_bool_prop(ctx, node, "disabled", env, false)?;
        let _ = writeln!(out, "{pad}.disabled({disabled_expr})");
    }
    Ok(())
}

fn emit_swift_ime_action_modifier(out: &mut String, node: &ViewNode, pad: &str) {
    if let Some(ime_kw) = prop_keyword(node, "ime-action") {
        let submit_label = match ime_kw {
            "done" => ".done",
            "go" => ".go",
            "next" => ".next",
            "search" => ".search",
            "send" => ".send",
            _ => ".return",
        };
        let _ = writeln!(out, "{pad}.submitLabel({submit_label})");
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_swift_submit_modifier(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    node_id: &str,
    actions: &HashMap<&str, &ActionDecl>,
    env: &HashMap<&str, ValueType>,
    pad: &str,
    indent: usize,
) -> Result<(), CompileError> {
    let submit_targets = ctx
        .screen
        .map(|screen| {
            refinel_core::collect_animation_trigger_targets(&screen.view, "submit", node_id)
        })
        .unwrap_or_default();
    let submit_action = node.prop("on-submit").and_then(|submit| match &submit.value {
        PropValue::ActionCall { name, args } => Some((name.as_str(), args.as_slice())),
        _ => None,
    });
    if submit_action.is_some() || !submit_targets.is_empty() {
        let _ = writeln!(out, "{pad}.onSubmit {{");
        if let Some((name, args)) = submit_action {
            emit_swift_single_action_call(out, name, args, actions, env, ctx, indent + 1)?;
        }
        for target in &submit_targets {
            let _ = writeln!(
                out,
                "{pad}    __refinelMotionReplay[{}, default: 0] += 1",
                swift_string_literal(target)
            );
        }
        let _ = writeln!(out, "{pad}}}");
    }
    Ok(())
}

fn node_or_control_flow_has_flex(node: &ViewNode) -> bool {
    if node.prop("flex").is_some() {
        return true;
    }
    match node.kind {
        ViewKind::If | ViewKind::For => node.children.iter().any(node_or_control_flow_has_flex),
        _ => false,
    }
}

fn emit_flex_weight_swift(
    ctx: &EmitCtx<'_>,
    val: &PropValue,
    env: &HashMap<&str, ValueType>,
) -> Result<String, CompileError> {
    match val {
        PropValue::Literal(LiteralValue::Int(i)) => Ok(format_number((*i as f64).max(0.001))),
        PropValue::Literal(LiteralValue::Float(f)) => Ok(format_number(f.max(0.001))),
        PropValue::Expr { expr, .. } => {
            let code = emit_expr(expr, env, None, true, ctx)?;
            Ok(format!("CGFloat(Swift.max(0.001, Double({code})))"))
        }
        _ => Ok("1".to_string()),
    }
}

fn emit_flex_layout_value(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    pad: &str,
) -> Result<(), CompileError> {
    if ctx.parent_flex_axis.is_some()
        && let Some(flex_prop) = node.prop("flex")
    {
        let w = emit_flex_weight_swift(ctx, &flex_prop.value, env)?;
        let _ = writeln!(out, "{pad}.layoutValue(key: RefinelFlexKey.self, value: {w})");
    }
    Ok(())
}

fn if_transition_spec(node: &ViewNode) -> Option<(&str, f64)> {
    if node.kind != ViewKind::If || (node.children.len() != 1 && node.children.len() != 2) {
        return None;
    }
    let tr = prop_keyword(node, "transition")?;
    if tr == "none" {
        return None;
    }
    let dur_ms = match node.prop("duration").map(|p| &p.value) {
        Some(PropValue::Literal(LiteralValue::Int(i))) => (*i as f64).max(1.0),
        Some(PropValue::Literal(LiteralValue::Float(f))) => f.max(1.0),
        _ => 250.0,
    };
    Some((tr, dur_ms))
}

fn swift_transition_expr(tr_kw: &str) -> &'static str {
    match tr_kw {
        "fade" => ".opacity",
        "scale" => ".scale(scale: 0.85).combined(with: .opacity)",
        "slide-up" => ".move(edge: .bottom).combined(with: .opacity)",
        "slide-down" => ".move(edge: .top).combined(with: .opacity)",
        "slide-left" => ".move(edge: .trailing).combined(with: .opacity)",
        "slide-right" => ".move(edge: .leading).combined(with: .opacity)",
        _ => ".identity",
    }
}

fn emit_ignores_safe_area_modifier(out: &mut String, root: &ViewNode, pad: &str) {
    let Some(prop) = root.prop("ignores-safe-area") else {
        return;
    };
    let edges = match &prop.value {
        PropValue::Literal(LiteralValue::Bool(true)) => Some(".all"),
        PropValue::Literal(LiteralValue::Bool(false)) => None,
        PropValue::Literal(LiteralValue::Keyword(kw)) => match kw.to_ascii_lowercase().as_str() {
            "all" => Some(".all"),
            "top" => Some(".top"),
            "bottom" => Some(".bottom"),
            "horizontal" => Some(".horizontal"),
            "vertical" => Some(".vertical"),
            _ => None,
        },
        _ => None,
    };
    if let Some(edges) = edges {
        let _ = writeln!(out, "{pad}.ignoresSafeArea(.all, edges: {edges})");
    }
}

fn apply_swift_text_transform(
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    expr: String,
) -> Result<String, CompileError> {
    if !node_has_prop_or_state(node, "text-transform") {
        return Ok(expr);
    }
    let has_state = node.states.iter().any(|s| s.prop("text-transform").is_some());
    if !has_state
        && let Some(PropValue::Literal(LiteralValue::Keyword(kw))) =
            node.prop("text-transform").map(|p| &p.value)
    {
        let normalized = kw.trim_start_matches(':').to_ascii_lowercase();
        if normalized == "none" {
            return Ok(expr);
        }
        return Ok(format!(
            "refinelApplyTextTransform({expr}, {})",
            swift_string_literal(&normalized)
        ));
    }
    let mode_expr = emit_stateful_expr(
        ctx,
        node,
        "text-transform",
        env,
        "\"none\"".to_string(),
        |v| match v {
            PropValue::Literal(LiteralValue::Keyword(kw)) => {
                Ok(swift_string_literal(kw.trim_start_matches(':')))
            }
            PropValue::Literal(LiteralValue::Str(s)) => Ok(swift_string_literal(s)),
            PropValue::Expr { .. } => emit_string_prop(ctx, v, env),
            _ => Ok("\"none\"".to_string()),
        },
    )?;
    Ok(format!("refinelApplyTextTransform({expr}, {mode_expr})"))
}

fn swift_transition_animation_expr(
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
) -> Result<Option<String>, CompileError> {
    if !node_has_prop_or_state(node, "transition-duration") {
        return Ok(None);
    }
    let has_state_dur = node
        .states
        .iter()
        .any(|s| s.prop("transition-duration").is_some());
    let static_dur_ms = if has_state_dur {
        None
    } else {
        match node.prop("transition-duration").map(|p| &p.value) {
            Some(PropValue::Literal(LiteralValue::Int(i))) => Some(*i as f64),
            Some(PropValue::Literal(LiteralValue::Float(f))) => Some(*f),
            _ => None,
        }
    };
    if let Some(ms) = static_dur_ms
        && ms <= 0.0
    {
        return Ok(None);
    }

    let dur_sec_expr = match static_dur_ms {
        Some(ms) => format_decimal((ms / 1000.0) as f32, 4),
        None => {
            let dur_ms_expr =
                emit_stateful_dimension_prop(ctx, node, "transition-duration", env, "0")?;
            format!("(Double({dur_ms_expr}) / 1000.0)")
        }
    };

    let curve_expr = match node.prop("transition-easing").map(|p| &p.value) {
        Some(PropValue::Literal(LiteralValue::Keyword(kw))) => {
            match refinel_core::AnimationEasing::from_keyword(kw) {
                Some(refinel_core::AnimationEasing::Linear) => {
                    format!("Animation.linear(duration: {dur_sec_expr})")
                }
                Some(easing) => {
                    let b = easing.to_bezier();
                    format!(
                        "Animation.timingCurve({}, {}, {}, {}, duration: {dur_sec_expr})",
                        format_decimal(b.x1, 4),
                        format_decimal(b.y1, 4),
                        format_decimal(b.x2, 4),
                        format_decimal(b.y2, 4)
                    )
                }
                None => {
                    let b = refinel_core::AnimationEasing::EaseOut.to_bezier();
                    format!(
                        "Animation.timingCurve({}, {}, {}, {}, duration: {dur_sec_expr})",
                        format_decimal(b.x1, 4),
                        format_decimal(b.y1, 4),
                        format_decimal(b.x2, 4),
                        format_decimal(b.y2, 4)
                    )
                }
            }
        }
        Some(PropValue::Literal(LiteralValue::Str(raw))) => {
            let b = refinel_core::CubicBezier::parse(raw)
                .unwrap_or_else(|_| refinel_core::AnimationEasing::EaseOut.to_bezier());
            format!(
                "Animation.timingCurve({}, {}, {}, {}, duration: {dur_sec_expr})",
                format_decimal(b.x1, 4),
                format_decimal(b.y1, 4),
                format_decimal(b.x2, 4),
                format_decimal(b.y2, 4)
            )
        }
        _ => {
            let b = refinel_core::AnimationEasing::EaseOut.to_bezier();
            format!(
                "Animation.timingCurve({}, {}, {}, {}, duration: {dur_sec_expr})",
                format_decimal(b.x1, 4),
                format_decimal(b.y1, 4),
                format_decimal(b.x2, 4),
                format_decimal(b.y2, 4)
            )
        }
    };

    let anim_expr = if static_dur_ms.is_some() {
        curve_expr
    } else {
        format!("({dur_sec_expr} > 0 ? Optional({curve_expr}) : nil)")
    };
    Ok(Some(anim_expr))
}

fn emit_swift_state_transition_animations(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    pad: &str,
) -> Result<(), CompileError> {
    if node.states.is_empty() {
        return Ok(());
    }
    let Some(anim_expr) = swift_transition_animation_expr(ctx, node, env)? else {
        return Ok(());
    };
    for st in &node.states {
        let cond_code = emit_expr(&st.condition, env, Some(&ValueType::Bool), false, ctx)?;
        let _ = writeln!(out, "{pad}.animation({anim_expr}, value: {cond_code})");
    }
    Ok(())
}

fn find_state_if_transition_source(node: &ViewNode) -> Option<&ViewNode> {
    for child in &node.children {
        if node_has_prop_or_state(child, "transition-duration") {
            return Some(child);
        }
        if child.kind == ViewKind::If
            && child
                .id
                .as_deref()
                .is_some_and(|id| id.contains("__state_if_"))
            && let Some(found) = find_state_if_transition_source(child)
        {
            return Some(found);
        }
    }
    None
}

fn emit_swift_state_if_transition_animation(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    pad: &str,
) -> Result<(), CompileError> {
    if node.kind != ViewKind::If
        || !node.id.as_deref().is_some_and(|id| id.contains("__state_if_"))
    {
        return Ok(());
    }
    let Some(cond) = &node.condition else {
        return Ok(());
    };
    let Some(source_node) = find_state_if_transition_source(node) else {
        return Ok(());
    };
    let Some(anim_expr) = swift_transition_animation_expr(ctx, source_node, env)? else {
        return Ok(());
    };
    let cond_code = emit_expr(cond, env, Some(&ValueType::Bool), false, ctx)?;
    let _ = writeln!(out, "{pad}.animation({anim_expr}, value: {cond_code})");
    Ok(())
}

fn emit_swift_child_transition_animations(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    children: &[&ViewNode],
    env: &HashMap<&str, ValueType>,
    pad: &str,
) -> Result<(), CompileError> {
    for child in children {
        if let Some((_tr, dur_ms)) = if_transition_spec(child)
            && let Some(cond) = &child.condition
        {
            let cond_code = emit_expr(cond, env, Some(&ValueType::Bool), true, ctx)?;
            let dur_sec = format_decimal((dur_ms / 1000.0) as f32, 4);
            let _ = writeln!(
                out,
                "{pad}.animation(.timingCurve(0.4, 0.0, 0.2, 1.0, duration: {dur_sec}), value: {cond_code})"
            );
        }
    }
    Ok(())
}

fn emit_swift_keyboard_type_modifier(out: &mut String, node: &ViewNode, pad: &str) {
    if let Some(kt_kw) = prop_keyword(node, "keyboard-type") {
        let ui_kt = match kt_kw {
            "email" => ".emailAddress",
            "number" => ".numberPad",
            "decimal" => ".decimalPad",
            "phone" => ".phonePad",
            "url" => ".URL",
            _ => ".default",
        };
        let _ = writeln!(out, "{pad}#if os(iOS)");
        let _ = writeln!(out, "{pad}.keyboardType({ui_kt})");
        let _ = writeln!(out, "{pad}#endif");
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_swift_on_refresh_modifier(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    actions: &HashMap<&str, &ActionDecl>,
    pad: &str,
    indent: usize,
) -> Result<(), CompileError> {
    let Some(refresh_prop) = node.prop("on-refresh") else {
        return Ok(());
    };
    let PropValue::ActionCall { name, args } = &refresh_prop.value else {
        return Ok(());
    };
    let action_decl = actions.get(name.as_str()).copied();
    let is_async =
        action_decl.is_some_and(|a| a.is_async() || stmt_contains_async_capability(&a.body));
    let method = swift_action_call_target(ctx.app, ctx.screen, name);
    let mut call_args = Vec::with_capacity(args.len());
    for (idx, arg) in args.iter().enumerate() {
        let expected = action_decl
            .and_then(|a| a.params.get(idx))
            .and_then(|p| p.ty.as_ref());
        call_args.push(emit_expr_coerced(arg, env, expected, ctx)?);
    }
    let call = format!("{method}({})", call_args.join(", "));
    let inner_pad = "    ".repeat(indent + 1);
    let _ = writeln!(out, "{pad}.refreshable {{");
    if is_async {
        let _ = writeln!(out, "{inner_pad}await {call}");
    } else {
        let _ = writeln!(out, "{inner_pad}await MainActor.run {{ {call} }}");
    }
    let _ = writeln!(out, "{pad}}}");
    Ok(())
}

fn emit_swift_layout_direction_modifier(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    pad: &str,
) -> Result<(), CompileError> {
    if !node_has_prop_or_state(node, "layout-direction") {
        return Ok(());
    }
    let kw_to_swift = |v: &PropValue| -> Result<String, CompileError> {
        match v {
            PropValue::Literal(LiteralValue::Keyword(kw)) if kw == "rtl" => {
                Ok("LayoutDirection.rightToLeft".to_string())
            }
            _ => Ok("LayoutDirection.leftToRight".to_string()),
        }
    };
    let base = match node.prop("layout-direction") {
        Some(p) => kw_to_swift(&p.value)?,
        None => "LayoutDirection.leftToRight".to_string(),
    };
    let dir_expr = emit_stateful_expr(ctx, node, "layout-direction", env, base, kw_to_swift)?;
    let _ = writeln!(out, "{pad}.environment(\\.layoutDirection, {dir_expr})");
    Ok(())
}

fn swift_no_overlay_open_guard(
    ctx: &EmitCtx<'_>,
    nodes: &[&ViewNode],
    kind_name: &str,
) -> Result<Option<String>, CompileError> {
    if nodes.is_empty() {
        return Ok(None);
    }
    let mut refs = Vec::with_capacity(nodes.len());
    for node in nodes {
        let bind_prop = node
            .prop("bind")
            .ok_or_else(|| CompileError::Internal(format!("{kind_name} node missing :bind")))?;
        let (_raw, state_ref, _) = emit_swift_state_bind(ctx, bind_prop, kind_name)?;
        if !refs.contains(&state_ref) {
            refs.push(state_ref);
        }
    }
    Ok(Some(format!("!({})", refs.join(" || "))))
}

fn swift_no_sheet_open_guard(
    ctx: &EmitCtx<'_>,
    sheets: &[&ViewNode],
) -> Result<Option<String>, CompileError> {
    swift_no_overlay_open_guard(ctx, sheets, "sheet")
}

#[allow(clippy::too_many_arguments)]
fn emit_swift_sheet_modifier(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    hoisted_dialogs: &[&ViewNode],
    env: &HashMap<&str, ValueType>,
    actions: &HashMap<&str, &ActionDecl>,
    indent: usize,
    loop_counter: &mut usize,
) -> Result<(), CompileError> {
    let pad = "    ".repeat(indent);
    let bind_prop = node
        .prop("bind")
        .ok_or_else(|| CompileError::Internal("sheet node missing :bind".to_string()))?;
    let (_raw, state_ref, _binding_expr) = emit_swift_state_bind(ctx, bind_prop, "sheet")?;
    let dismiss_action = node.prop("on-dismiss").and_then(|d| match &d.value {
        PropValue::ActionCall { name, args } => Some((name.as_str(), args.as_slice())),
        _ => None,
    });
    let anchor = AlignAnchor::from_keyword_for_kind(ViewKind::VStack, prop_keyword(node, "align"));
    let align = swift_horizontal_alignment(anchor.horizontal);
    let gap = match node.prop("gap") {
        Some(p) => emit_dimension_prop(ctx, &p.value, env)?,
        None => "0".to_string(),
    };
    let radius = emit_stateful_dimension_prop(ctx, node, "radius", env, "16")?;
    let sheet_id = swift_string_literal(node.id.as_deref().unwrap_or(""));
    let child_ctx = EmitCtx {
        parent_flex_axis: None,
        ..*ctx
    };
    let body_children: Vec<&ViewNode> = node.children.iter().collect();
    let no_dialog_open_guard = swift_no_overlay_open_guard(ctx, hoisted_dialogs, "dialog")?;

    let _ = writeln!(out, "{pad}.background {{");
    let _ = writeln!(
        out,
        "{pad}    Color.clear.allowsHitTesting(false).sheet(isPresented: Binding("
    );
    let _ = writeln!(out, "{pad}        get: {{ {state_ref} }},");
    if let Some((name, args)) = dismiss_action {
        let _ = writeln!(out, "{pad}        set: {{ __newVal in");
        let _ = writeln!(out, "{pad}            let __wasOpen = {state_ref}");
        let _ = writeln!(out, "{pad}            {state_ref} = __newVal");
        let _ = writeln!(out, "{pad}            if __wasOpen && !__newVal {{");
        emit_swift_single_action_call(out, name, args, actions, env, ctx, indent + 4)?;
        let _ = writeln!(out, "{pad}            }}");
        let _ = writeln!(out, "{pad}        }}");
    } else {
        let _ = writeln!(out, "{pad}        set: {{ {state_ref} = $0 }}");
    }
    let _ = writeln!(out, "{pad}    )) {{");
    let inner_pad = format!("{pad}        ");
    let _ = writeln!(
        out,
        "{inner_pad}VStack(alignment: {align}, spacing: {gap}) {{"
    );
    for child in &body_children {
        emit_view_node(
            out,
            &child_ctx,
            child,
            env,
            actions,
            indent + 3,
            false,
            loop_counter,
            &[],
        )?;
    }
    let _ = writeln!(out, "{inner_pad}}}");
    emit_swift_child_transition_animations(out, &child_ctx, &body_children, env, &inner_pad)?;
    emit_swift_padding_modifiers(out, ctx, node, env, &inner_pad, Some("20"))?;
    if node_has_prop_or_state(node, "max-height") {
        let max_h = emit_stateful_dimension_prop(ctx, node, "max-height", env, "0")?;
        let _ = writeln!(out, "{inner_pad}.frame(maxHeight: CGFloat({max_h}))");
    }
    emit_swift_layout_direction_modifier(out, ctx, node, env, &inner_pad)?;
    if node_has_prop_or_state(node, "backdrop-blur") {
        emit_backdrop_blur_only_modifier(out, ctx, node, env, &inner_pad)?;
    }
    if node_has_prop_or_state(node, "clip") {
        emit_clip_shape_modifier(out, ctx, node, env, &inner_pad, false, "16")?;
    }
    if node_has_prop_or_state(node, "shadow")
        || node_has_prop_or_state(node, "shadow-color")
        || node_has_prop_or_state(node, "shadow-x")
        || node_has_prop_or_state(node, "shadow-y")
        || node_has_prop_or_state(node, "shadow-blur")
        || node_has_prop_or_state(node, "shadow-spread")
    {
        emit_shadow_modifier(out, ctx, node, env, &inner_pad, "16")?;
    }
    emit_border_overlay(out, ctx, node, env, &inner_pad, "16")?;
    if node_has_prop_or_state(node, "opacity") {
        let base = match node.prop("opacity") {
            Some(p) => emit_opacity_value_swift(ctx, &p.value, env)?,
            None => "1.0".to_string(),
        };
        let op = emit_stateful_expr(ctx, node, "opacity", env, base, |v| {
            emit_opacity_value_swift(ctx, v, env)
        })?;
        let _ = writeln!(out, "{inner_pad}.opacity({op})");
    }
    let _ = writeln!(out, "{inner_pad}#if os(macOS)");
    let _ = writeln!(out, "{inner_pad}.background {{");
    let _ = writeln!(out, "{inner_pad}    Button(\"\") {{");
    if let Some(guard_expr) = &no_dialog_open_guard {
        let _ = writeln!(out, "{inner_pad}        if {guard_expr} {{");
        let _ = writeln!(out, "{inner_pad}            {state_ref} = false");
        if let Some((name, args)) = dismiss_action {
            emit_swift_single_action_call(out, name, args, actions, env, ctx, indent + 5)?;
        }
        let _ = writeln!(out, "{inner_pad}        }}");
    } else {
        let _ = writeln!(out, "{inner_pad}        {state_ref} = false");
        if let Some((name, args)) = dismiss_action {
            emit_swift_single_action_call(out, name, args, actions, env, ctx, indent + 4)?;
        }
    }
    let _ = writeln!(out, "{inner_pad}    }}");
    let _ = writeln!(out, "{inner_pad}    .keyboardShortcut(.cancelAction)");
    let _ = writeln!(out, "{inner_pad}    .frame(width: 0, height: 0)");
    let _ = writeln!(out, "{inner_pad}    .opacity(0)");
    let _ = writeln!(out, "{inner_pad}    .accessibilityHidden(true)");
    let _ = writeln!(out, "{inner_pad}}}");
    let _ = writeln!(out, "{inner_pad}#endif");
    if !hoisted_dialogs.is_empty() {
        emit_swift_dialog_overlay(
            out,
            ctx,
            hoisted_dialogs,
            None,
            env,
            actions,
            indent + 2,
            loop_counter,
        )?;
    }
    let _ = writeln!(out, "{inner_pad}.presentationCornerRadius({radius})");
    if node_has_prop_or_state(node, "bg") {
        let has_radial = bg_has_radial_gradient(node);
        if has_radial {
            emit_background_view_builder_modifier(
                out,
                ctx,
                node,
                env,
                &inner_pad,
                "presentationBackground",
            )?;
        } else {
            let bg_expr = emit_bg_shape_style_expr(ctx, node, env)?;
            let _ = writeln!(out, "{inner_pad}.presentationBackground({bg_expr})");
        }
    } else {
        let _ = writeln!(
            out,
            "{inner_pad}.presentationBackground(RefinelTokens.dynamicColor(light: \"#FFFFFF\", dark: \"#1C1C1E\"))"
        );
    }
    let _ = writeln!(out, "{inner_pad}#if os(iOS)");
    let _ = writeln!(out, "{inner_pad}.presentationDetents([.medium, .large])");
    let _ = writeln!(out, "{inner_pad}.presentationDragIndicator(.hidden)");
    let _ = writeln!(out, "{inner_pad}#endif");
    let _ = writeln!(out, "{inner_pad}.id({sheet_id})");
    let _ = writeln!(out, "{pad}    }}");
    let _ = writeln!(out, "{pad}}}");
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn emit_swift_dialog_overlay(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    dialogs: &[&ViewNode],
    outer_guard: Option<&str>,
    env: &HashMap<&str, ValueType>,
    actions: &HashMap<&str, &ActionDecl>,
    indent: usize,
    loop_counter: &mut usize,
) -> Result<(), CompileError> {
    let pad = "    ".repeat(indent);
    let _ = writeln!(out, "{pad}.overlay {{");
    let inner_indent = if let Some(guard_expr) = outer_guard {
        let _ = writeln!(out, "{pad}    if {guard_expr} {{");
        indent + 1
    } else {
        indent
    };
    let dpad = "    ".repeat(inner_indent);
    for node in dialogs {
        let bind_prop = node
            .prop("bind")
            .ok_or_else(|| CompileError::Internal("dialog node missing :bind".to_string()))?;
        let (_raw, state_ref, _binding_expr) = emit_swift_state_bind(ctx, bind_prop, "dialog")?;
        let dismiss_action = node.prop("on-dismiss").and_then(|d| match &d.value {
            PropValue::ActionCall { name, args } => Some((name.as_str(), args.as_slice())),
            _ => None,
        });
        let static_dismissible = match node.prop("dismissible").map(|p| &p.value) {
            None => Some(true),
            Some(PropValue::Literal(LiteralValue::Bool(b))) => Some(*b),
            _ => None,
        };
        let dynamic_dismissible = if static_dismissible.is_none() {
            Some(emit_stateful_bool_prop(ctx, node, "dismissible", env, true)?)
        } else {
            None
        };
        let anchor =
            AlignAnchor::from_keyword_for_kind(ViewKind::VStack, prop_keyword(node, "align"));
        let align = swift_horizontal_alignment(anchor.horizontal);
        let gap = match node.prop("gap") {
            Some(p) => emit_dimension_prop(ctx, &p.value, env)?,
            None => "0".to_string(),
        };
        let max_w = match node.prop("max-width") {
            Some(p) => emit_dimension_prop(ctx, &p.value, env)?,
            None => "420".to_string(),
        };
        let fixed_w = node
            .prop("width")
            .filter(|p| !p.is_fill() && p.percent().is_none())
            .map(|p| emit_dimension_prop(ctx, &p.value, env))
            .transpose()?;
        let dialog_id = swift_string_literal(node.id.as_deref().unwrap_or(""));
        let child_ctx = EmitCtx {
            parent_flex_axis: None,
            ..*ctx
        };
        let body_children: Vec<&ViewNode> = node.children.iter().collect();

        let _ = writeln!(out, "{dpad}    if {state_ref} {{");
        let _ = writeln!(out, "{dpad}        ZStack {{");
        let _ = writeln!(out, "{dpad}            Color.black.opacity(0.4)");
        let _ = writeln!(out, "{dpad}                .ignoresSafeArea()");
        if static_dismissible != Some(false) {
            let _ = writeln!(out, "{dpad}                .onTapGesture {{");
            if let Some(d_expr) = &dynamic_dismissible {
                let _ = writeln!(out, "{dpad}                    if {d_expr} {{");
                let _ = writeln!(out, "{dpad}                        {state_ref} = false");
                if let Some((name, args)) = dismiss_action {
                    emit_swift_single_action_call(
                        out,
                        name,
                        args,
                        actions,
                        env,
                        ctx,
                        inner_indent + 6,
                    )?;
                }
                let _ = writeln!(out, "{dpad}                    }}");
            } else {
                let _ = writeln!(out, "{dpad}                    {state_ref} = false");
                if let Some((name, args)) = dismiss_action {
                    emit_swift_single_action_call(
                        out,
                        name,
                        args,
                        actions,
                        env,
                        ctx,
                        inner_indent + 5,
                    )?;
                }
            }
            let _ = writeln!(out, "{dpad}                }}");
        }
        let card_pad = format!("{dpad}            ");
        let _ = writeln!(
            out,
            "{card_pad}VStack(alignment: {align}, spacing: {gap}) {{"
        );
        for child in &body_children {
            emit_view_node(
                out,
                &child_ctx,
                child,
                env,
                actions,
                inner_indent + 4,
                false,
                loop_counter,
                &[],
            )?;
        }
        let _ = writeln!(out, "{card_pad}}}");
        emit_swift_child_transition_animations(out, &child_ctx, &body_children, env, &card_pad)?;
        emit_swift_padding_modifiers(out, ctx, node, env, &card_pad, Some("20"))?;
        if let Some(w) = &fixed_w {
            let _ = writeln!(
                out,
                "{card_pad}.frame(width: Swift.min(CGFloat({w}), CGFloat({max_w})))"
            );
        } else {
            let _ = writeln!(out, "{card_pad}.frame(maxWidth: CGFloat({max_w}))");
        }
        if node_has_prop_or_state(node, "max-height") {
            let max_h = emit_stateful_dimension_prop(ctx, node, "max-height", env, "0")?;
            let _ = writeln!(out, "{card_pad}.frame(maxHeight: CGFloat({max_h}))");
        }
        if node_has_prop_or_state(node, "bg") {
            let dialog_shape = if swift_node_will_statically_clip(node, true) {
                None
            } else {
                Some(emit_corner_shape_swift(ctx, node, env, "16")?)
            };
            emit_background_modifiers_with_shape(
                out,
                ctx,
                node,
                env,
                &card_pad,
                dialog_shape.as_deref(),
            )?;
        } else if node_has_prop_or_state(node, "backdrop-blur") {
            let dialog_shape = if swift_node_will_statically_clip(node, true) {
                None
            } else {
                Some(emit_corner_shape_swift(ctx, node, env, "16")?)
            };
            emit_backdrop_blur_only_modifier_with_shape(
                out,
                ctx,
                node,
                env,
                &card_pad,
                dialog_shape.as_deref(),
            )?;
        } else if swift_node_will_statically_clip(node, true) {
            let _ = writeln!(
                out,
                "{card_pad}.background(RefinelTokens.dynamicColor(light: \"#FFFFFF\", dark: \"#1C1C1E\"))"
            );
        } else {
            let shape = emit_corner_shape_swift(ctx, node, env, "16")?;
            let _ = writeln!(
                out,
                "{card_pad}.background(RefinelTokens.dynamicColor(light: \"#FFFFFF\", dark: \"#1C1C1E\"), in: {shape})"
            );
        }
        if static_dismissible != Some(false) {
            let _ = writeln!(out, "{card_pad}#if os(macOS)");
            let _ = writeln!(out, "{card_pad}.background {{");
            let _ = writeln!(out, "{card_pad}    Button(\"\") {{");
            if let Some(d_expr) = &dynamic_dismissible {
                let _ = writeln!(out, "{card_pad}        if {d_expr} {{");
                let _ = writeln!(out, "{card_pad}            {state_ref} = false");
                if let Some((name, args)) = dismiss_action {
                    emit_swift_single_action_call(
                        out,
                        name,
                        args,
                        actions,
                        env,
                        ctx,
                        inner_indent + 6,
                    )?;
                }
                let _ = writeln!(out, "{card_pad}        }}");
            } else {
                let _ = writeln!(out, "{card_pad}        {state_ref} = false");
                if let Some((name, args)) = dismiss_action {
                    emit_swift_single_action_call(
                        out,
                        name,
                        args,
                        actions,
                        env,
                        ctx,
                        inner_indent + 5,
                    )?;
                }
            }
            let _ = writeln!(out, "{card_pad}    }}");
            let _ = writeln!(out, "{card_pad}    .keyboardShortcut(.cancelAction)");
            let _ = writeln!(out, "{card_pad}    .frame(width: 0, height: 0)");
            let _ = writeln!(out, "{card_pad}    .opacity(0)");
            let _ = writeln!(out, "{card_pad}    .accessibilityHidden(true)");
            let _ = writeln!(out, "{card_pad}}}");
            let _ = writeln!(out, "{card_pad}#endif");
        }
        emit_clip_shape_modifier(out, ctx, node, env, &card_pad, true, "16")?;
        emit_shadow_modifier(out, ctx, node, env, &card_pad, "16")?;
        emit_border_overlay(out, ctx, node, env, &card_pad, "16")?;
        if node_has_prop_or_state(node, "opacity") {
            let base = match node.prop("opacity") {
                Some(p) => emit_opacity_value_swift(ctx, &p.value, env)?,
                None => "1.0".to_string(),
            };
            let op = emit_stateful_expr(ctx, node, "opacity", env, base, |v| {
                emit_opacity_value_swift(ctx, v, env)
            })?;
            let _ = writeln!(out, "{card_pad}.opacity({op})");
        }
        emit_swift_layout_direction_modifier(out, ctx, node, env, &card_pad)?;
        let _ = writeln!(out, "{card_pad}.padding(.horizontal, 24)");
        let _ = writeln!(out, "{card_pad}.accessibilityAddTraits(.isModal)");
        let _ = writeln!(out, "{dpad}        }}");
        let _ = writeln!(out, "{dpad}        .id({dialog_id})");
        let _ = writeln!(out, "{dpad}    }}");
    }
    if outer_guard.is_some() {
        let _ = writeln!(out, "{pad}    }}");
    }
    let _ = writeln!(out, "{pad}}}");
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn emit_swift_on_change_modifier(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    node_id: &str,
    state_ref: &str,
    actions: &HashMap<&str, &ActionDecl>,
    env: &HashMap<&str, ValueType>,
    pad: &str,
    indent: usize,
) -> Result<(), CompileError> {
    let change_targets = ctx
        .screen
        .map(|screen| {
            refinel_core::collect_animation_trigger_targets(&screen.view, "change", node_id)
        })
        .unwrap_or_default();
    let change_action = node.prop("on-change").and_then(|c| match &c.value {
        PropValue::ActionCall { name, args } => Some((name.as_str(), args.as_slice())),
        _ => None,
    });
    let max_len_expr = match node.prop("max-length").map(|p| &p.value) {
        Some(PropValue::Literal(LiteralValue::Int(i))) => Some((*i).max(0).to_string()),
        Some(PropValue::Expr { expr, .. }) => {
            let code = emit_expr_coerced(expr, env, Some(&ValueType::Int), ctx)?;
            Some(format!("Swift.max(0, {code})"))
        }
        _ => None,
    };
    let has_side_effects = change_action.is_some() || !change_targets.is_empty();
    if let Some(max_len) = max_len_expr {
        if has_side_effects {
            let _ = writeln!(out, "{pad}.onChange(of: {state_ref}) {{ __old, __val in");
            let _ = writeln!(out, "{pad}    let __maxLen = {max_len}");
            let _ = writeln!(
                out,
                "{pad}    let __trunc = String(String.UnicodeScalarView(__val.unicodeScalars.prefix(__maxLen)))"
            );
            let _ = writeln!(out, "{pad}    if __trunc != __val {{");
            let _ = writeln!(out, "{pad}        {state_ref} = __trunc");
            let _ = writeln!(out, "{pad}        if __trunc != __old {{");
            if let Some((name, args)) = change_action {
                emit_swift_single_action_call(out, name, args, actions, env, ctx, indent + 3)?;
            }
            for target in &change_targets {
                let _ = writeln!(
                    out,
                    "{pad}            __refinelMotionReplay[{}, default: 0] += 1",
                    swift_string_literal(target)
                );
            }
            let _ = writeln!(out, "{pad}        }}");
            let _ = writeln!(out, "{pad}        return");
            let _ = writeln!(out, "{pad}    }}");
            let _ = writeln!(out, "{pad}    if __old.unicodeScalars.count > __maxLen {{");
            let _ = writeln!(out, "{pad}        return");
            let _ = writeln!(out, "{pad}    }}");
            if let Some((name, args)) = change_action {
                emit_swift_single_action_call(out, name, args, actions, env, ctx, indent + 1)?;
            }
            for target in &change_targets {
                let _ = writeln!(
                    out,
                    "{pad}    __refinelMotionReplay[{}, default: 0] += 1",
                    swift_string_literal(target)
                );
            }
            let _ = writeln!(out, "{pad}}}");
        } else {
            let _ = writeln!(out, "{pad}.onChange(of: {state_ref}) {{ _, __val in");
            let _ = writeln!(
                out,
                "{pad}    let __trunc = String(String.UnicodeScalarView(__val.unicodeScalars.prefix({max_len})))"
            );
            let _ = writeln!(out, "{pad}    if __trunc != __val {{");
            let _ = writeln!(out, "{pad}        {state_ref} = __trunc");
            let _ = writeln!(out, "{pad}    }}");
            let _ = writeln!(out, "{pad}}}");
        }
    } else if has_side_effects {
        let _ = writeln!(out, "{pad}.onChange(of: {state_ref}) {{ _, _ in");
        if let Some((name, args)) = change_action {
            emit_swift_single_action_call(out, name, args, actions, env, ctx, indent + 1)?;
        }
        for target in &change_targets {
            let _ = writeln!(
                out,
                "{pad}    __refinelMotionReplay[{}, default: 0] += 1",
                swift_string_literal(target)
            );
        }
        let _ = writeln!(out, "{pad}}}");
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn emit_swift_alert_modifier(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    actions: &HashMap<&str, &ActionDecl>,
    pad: &str,
    indent: usize,
) -> Result<(), CompileError> {
    let bind_prop = node
        .prop("bind")
        .ok_or_else(|| CompileError::Internal("alert node missing :bind".to_string()))?;
    let (_raw, state_ref, binding_expr) = emit_swift_state_bind(ctx, bind_prop, "alert")?;
    let title_prop = node
        .prop("title")
        .ok_or_else(|| CompileError::Internal("alert node missing :title".to_string()))?;
    let title_expr = emit_string_prop(ctx, &title_prop.value, env)?;
    let confirm_label = match node.prop("confirm-label") {
        Some(p) => emit_string_prop(ctx, &p.value, env)?,
        None => "\"OK\"".to_string(),
    };
    let cancel_label = match node.prop("cancel-label") {
        Some(p) => Some(emit_string_prop(ctx, &p.value, env)?),
        None => None,
    };
    let message_expr = match node.prop("message") {
        Some(p) => Some(emit_string_prop(ctx, &p.value, env)?),
        None => None,
    };

    let _ = writeln!(out, "{pad}.alert({title_expr}, isPresented: {binding_expr}) {{");
    let _ = writeln!(out, "{pad}    Button({confirm_label}) {{");
    let _ = writeln!(out, "{pad}        {state_ref} = false");
    if let Some(confirm_prop) = node.prop("on-confirm")
        && let PropValue::ActionCall { name, args } = &confirm_prop.value
    {
        emit_swift_single_action_call(out, name, args, actions, env, ctx, indent + 2)?;
    }
    let _ = writeln!(out, "{pad}    }}");
    if let Some(cancel_lbl) = cancel_label {
        let _ = writeln!(out, "{pad}    Button({cancel_lbl}, role: .cancel) {{");
        let _ = writeln!(out, "{pad}        {state_ref} = false");
        if let Some(dismiss_prop) = node.prop("on-dismiss")
            && let PropValue::ActionCall { name, args } = &dismiss_prop.value
        {
            emit_swift_single_action_call(out, name, args, actions, env, ctx, indent + 2)?;
        }
        let _ = writeln!(out, "{pad}    }}");
    }
    if let Some(msg) = message_expr {
        let _ = writeln!(out, "{pad}}} message: {{");
        let _ = writeln!(out, "{pad}    Text({msg})");
        let _ = writeln!(out, "{pad}}}");
    } else {
        let _ = writeln!(out, "{pad}}}");
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn emit_swift_gesture_modifiers(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    actions: &HashMap<&str, &ActionDecl>,
    node_id: &str,
    pad: &str,
    indent: usize,
    include_tap: bool,
) -> Result<(), CompileError> {
    let double_tap_action = node.prop("on-double-tap").and_then(|p| match &p.value {
        PropValue::ActionCall { name, args } => Some((name.as_str(), args.as_slice())),
        _ => None,
    });
    let long_press_action = node.prop("on-long-press").and_then(|p| match &p.value {
        PropValue::ActionCall { name, args } => Some((name.as_str(), args.as_slice())),
        _ => None,
    });
    let tap_targets = if include_tap {
        ctx.screen
            .map(|screen| {
                refinel_core::collect_animation_trigger_targets(&screen.view, "tap", node_id)
            })
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let tap_action = if include_tap {
        node.prop("on-tap").and_then(|tap| match &tap.value {
            PropValue::ActionCall { name, args } => Some((name.as_str(), args.as_slice())),
            _ => None,
        })
    } else {
        None
    };

    let has_any = double_tap_action.is_some()
        || long_press_action.is_some()
        || tap_action.is_some()
        || !tap_targets.is_empty();
    if !has_any {
        return Ok(());
    }
    if include_tap {
        let _ = writeln!(out, "{pad}.contentShape(Rectangle())");
    }
    if let Some((name, args)) = double_tap_action {
        let _ = writeln!(out, "{pad}.onTapGesture(count: 2) {{");
        emit_swift_single_action_call(out, name, args, actions, env, ctx, indent + 1)?;
        let _ = writeln!(out, "{pad}}}");
    }
    if let Some((name, args)) = long_press_action {
        let _ = writeln!(out, "{pad}.onLongPressGesture {{");
        emit_swift_single_action_call(out, name, args, actions, env, ctx, indent + 1)?;
        let _ = writeln!(out, "{pad}}}");
    }
    if tap_action.is_some() || !tap_targets.is_empty() {
        let _ = writeln!(out, "{pad}.onTapGesture {{");
        if let Some((name, args)) = tap_action {
            emit_swift_single_action_call(out, name, args, actions, env, ctx, indent + 1)?;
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
    Ok(())
}

fn emit_swift_padding_modifiers(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    pad: &str,
    default_padding: Option<&str>,
) -> Result<(), CompileError> {
    let has_sides = node_has_prop_or_state(node, "padding-top")
        || node_has_prop_or_state(node, "padding-right")
        || node_has_prop_or_state(node, "padding-bottom")
        || node_has_prop_or_state(node, "padding-left");
    let has_axes =
        node_has_prop_or_state(node, "padding-x") || node_has_prop_or_state(node, "padding-y");
    let has_base = node_has_prop_or_state(node, "padding");

    if has_sides {
        let base_expr = if has_base {
            emit_stateful_dimension_prop(ctx, node, "padding", env, "0")?
        } else {
            "0".to_string()
        };
        let x_expr = if node_has_prop_or_state(node, "padding-x") {
            emit_stateful_dimension_prop(ctx, node, "padding-x", env, &base_expr)?
        } else {
            base_expr.clone()
        };
        let y_expr = if node_has_prop_or_state(node, "padding-y") {
            emit_stateful_dimension_prop(ctx, node, "padding-y", env, &base_expr)?
        } else {
            base_expr
        };
        let top = if node_has_prop_or_state(node, "padding-top") {
            emit_stateful_dimension_prop(ctx, node, "padding-top", env, &y_expr)?
        } else {
            y_expr.clone()
        };
        let bottom = if node_has_prop_or_state(node, "padding-bottom") {
            emit_stateful_dimension_prop(ctx, node, "padding-bottom", env, &y_expr)?
        } else {
            y_expr
        };
        let leading = if node_has_prop_or_state(node, "padding-left") {
            emit_stateful_dimension_prop(ctx, node, "padding-left", env, &x_expr)?
        } else {
            x_expr.clone()
        };
        let trailing = if node_has_prop_or_state(node, "padding-right") {
            emit_stateful_dimension_prop(ctx, node, "padding-right", env, &x_expr)?
        } else {
            x_expr
        };
        let _ = writeln!(
            out,
            "{pad}.padding(EdgeInsets(top: {top}, leading: {leading}, bottom: {bottom}, trailing: {trailing}))"
        );
    } else if has_axes {
        let base_expr = if has_base {
            emit_stateful_dimension_prop(ctx, node, "padding", env, "0")?
        } else {
            "0".to_string()
        };
        let x_val = if node_has_prop_or_state(node, "padding-x") {
            emit_stateful_dimension_prop(ctx, node, "padding-x", env, &base_expr)?
        } else {
            base_expr.clone()
        };
        let y_val = if node_has_prop_or_state(node, "padding-y") {
            emit_stateful_dimension_prop(ctx, node, "padding-y", env, &base_expr)?
        } else {
            base_expr
        };
        let _ = writeln!(out, "{pad}.padding(.horizontal, {x_val})");
        let _ = writeln!(out, "{pad}.padding(.vertical, {y_val})");
    } else if has_base {
        let p_val = emit_stateful_dimension_prop(ctx, node, "padding", env, "0")?;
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
    let has_sides = node_has_prop_or_state(node, "margin-top")
        || node_has_prop_or_state(node, "margin-right")
        || node_has_prop_or_state(node, "margin-bottom")
        || node_has_prop_or_state(node, "margin-left");
    let has_axes =
        node_has_prop_or_state(node, "margin-x") || node_has_prop_or_state(node, "margin-y");
    let has_base = node_has_prop_or_state(node, "margin");

    if has_sides {
        let base_expr = if has_base {
            emit_stateful_dimension_prop(ctx, node, "margin", env, "0")?
        } else {
            "0".to_string()
        };
        let x_expr = if node_has_prop_or_state(node, "margin-x") {
            emit_stateful_dimension_prop(ctx, node, "margin-x", env, &base_expr)?
        } else {
            base_expr.clone()
        };
        let y_expr = if node_has_prop_or_state(node, "margin-y") {
            emit_stateful_dimension_prop(ctx, node, "margin-y", env, &base_expr)?
        } else {
            base_expr
        };
        let top = if node_has_prop_or_state(node, "margin-top") {
            emit_stateful_dimension_prop(ctx, node, "margin-top", env, &y_expr)?
        } else {
            y_expr.clone()
        };
        let bottom = if node_has_prop_or_state(node, "margin-bottom") {
            emit_stateful_dimension_prop(ctx, node, "margin-bottom", env, &y_expr)?
        } else {
            y_expr
        };
        let leading = if node_has_prop_or_state(node, "margin-left") {
            emit_stateful_dimension_prop(ctx, node, "margin-left", env, &x_expr)?
        } else {
            x_expr.clone()
        };
        let trailing = if node_has_prop_or_state(node, "margin-right") {
            emit_stateful_dimension_prop(ctx, node, "margin-right", env, &x_expr)?
        } else {
            x_expr
        };
        let _ = writeln!(
            out,
            "{pad}.padding(EdgeInsets(top: {top}, leading: {leading}, bottom: {bottom}, trailing: {trailing}))"
        );
    } else if has_axes {
        let base_expr = if has_base {
            Some(emit_stateful_dimension_prop(ctx, node, "margin", env, "0")?)
        } else {
            None
        };
        if node_has_prop_or_state(node, "margin-x") {
            let fallback = base_expr.as_deref().unwrap_or("0");
            let v = emit_stateful_dimension_prop(ctx, node, "margin-x", env, fallback)?;
            let _ = writeln!(out, "{pad}.padding(.horizontal, {v})");
        } else if let Some(v) = &base_expr {
            let _ = writeln!(out, "{pad}.padding(.horizontal, {v})");
        }
        if node_has_prop_or_state(node, "margin-y") {
            let fallback = base_expr.as_deref().unwrap_or("0");
            let v = emit_stateful_dimension_prop(ctx, node, "margin-y", env, fallback)?;
            let _ = writeln!(out, "{pad}.padding(.vertical, {v})");
        } else if let Some(v) = &base_expr {
            let _ = writeln!(out, "{pad}.padding(.vertical, {v})");
        }
    } else if has_base {
        let m_val = emit_stateful_dimension_prop(ctx, node, "margin", env, "0")?;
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
    indent: usize,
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
    emit_background_modifiers(out, ctx, node, env, pad)?;
    emit_clip_shape_modifier(out, ctx, node, env, pad, false, "0")?;
    emit_shadow_modifier(out, ctx, node, env, pad, "0")?;
    emit_border_overlay(out, ctx, node, env, pad, "0")?;
    emit_swift_layout_direction_modifier(out, ctx, node, env, pad)?;
    emit_swift_gesture_modifiers(out, ctx, node, env, actions, node_id, pad, indent, true)?;
    emit_swift_margin_modifiers(out, ctx, node, env, pad)?;

    Ok(())
}

fn node_has_prop_or_state(node: &ViewNode, name: &str) -> bool {
    node.prop(name).is_some() || node.states.iter().any(|s| s.prop(name).is_some())
}

fn emit_stateful_expr<F>(
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    prop_name: &str,
    env: &HashMap<&str, ValueType>,
    base_expr: String,
    mut emit_val: F,
) -> Result<String, CompileError>
where
    F: FnMut(&PropValue) -> Result<String, CompileError>,
{
    let mut acc = base_expr;
    for st in &node.states {
        if let Some(p) = st.prop(prop_name) {
            let cond = emit_expr(&st.condition, env, Some(&ValueType::Bool), false, ctx)?;
            let val = emit_val(&p.value)?;
            acc = format!("({cond} ? {val} : {acc})");
        }
    }
    Ok(acc)
}

fn emit_stateful_color_prop(
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    prop_name: &str,
    env: &HashMap<&str, ValueType>,
    default_expr: &str,
) -> Result<String, CompileError> {
    let base = match node.prop(prop_name) {
        Some(p) => emit_color_prop(ctx.app, &p.value)?,
        None => default_expr.to_string(),
    };
    emit_stateful_expr(ctx, node, prop_name, env, base, |v| {
        emit_color_prop(ctx.app, v)
    })
}

fn emit_stateful_dimension_prop(
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    prop_name: &str,
    env: &HashMap<&str, ValueType>,
    default_expr: &str,
) -> Result<String, CompileError> {
    let base = match node.prop(prop_name) {
        Some(p) => emit_dimension_prop(ctx, &p.value, env)?,
        None => default_expr.to_string(),
    };
    emit_stateful_expr(ctx, node, prop_name, env, base, |v| {
        emit_dimension_prop(ctx, v, env)
    })
}

fn emit_stateful_string_prop(
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    prop_name: &str,
    env: &HashMap<&str, ValueType>,
    default_expr: &str,
) -> Result<String, CompileError> {
    let base = match node.prop(prop_name) {
        Some(p) => emit_string_prop(ctx, &p.value, env)?,
        None => default_expr.to_string(),
    };
    emit_stateful_expr(ctx, node, prop_name, env, base, |v| {
        emit_string_prop(ctx, v, env)
    })
}

fn emit_stateful_bool_prop(
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    prop_name: &str,
    env: &HashMap<&str, ValueType>,
    default_val: bool,
) -> Result<String, CompileError> {
    let emit_b = |v: &PropValue| -> Result<String, CompileError> {
        match v {
            PropValue::Literal(LiteralValue::Bool(b)) => {
                Ok(if *b { "true" } else { "false" }.to_string())
            }
            PropValue::Expr { expr, .. } => {
                emit_expr(expr, env, Some(&ValueType::Bool), false, ctx)
            }
            _ => Ok(if default_val { "true" } else { "false" }.to_string()),
        }
    };
    let base = match node.prop(prop_name) {
        Some(p) => emit_b(&p.value)?,
        None => if default_val { "true" } else { "false" }.to_string(),
    };
    emit_stateful_expr(ctx, node, prop_name, env, base, emit_b)
}

fn emit_stateful_int_prop(
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    prop_name: &str,
    env: &HashMap<&str, ValueType>,
    default_expr: &str,
) -> Result<String, CompileError> {
    let emit_i = |v: &PropValue| -> Result<String, CompileError> {
        match v {
            PropValue::Literal(LiteralValue::Int(i)) => Ok(i.to_string()),
            PropValue::Expr { expr, .. } => {
                emit_expr(expr, env, Some(&ValueType::Int), false, ctx)
            }
            _ => Ok(default_expr.to_string()),
        }
    };
    let base = match node.prop(prop_name) {
        Some(p) => emit_i(&p.value)?,
        None => default_expr.to_string(),
    };
    emit_stateful_expr(ctx, node, prop_name, env, base, emit_i)
}

fn emit_opacity_value_swift(
    ctx: &EmitCtx<'_>,
    val: &PropValue,
    env: &HashMap<&str, ValueType>,
) -> Result<String, CompileError> {
    match val {
        PropValue::Literal(LiteralValue::Int(i)) => {
            Ok(format_number((*i as f64).clamp(0.0, 1.0)))
        }
        PropValue::Literal(LiteralValue::Float(f)) => Ok(format_number(f.clamp(0.0, 1.0))),
        PropValue::Literal(LiteralValue::Percent(p)) => {
            Ok(format_number((p / 100.0).clamp(0.0, 1.0)))
        }
        PropValue::Expr { expr, .. } => {
            let code = emit_expr(expr, env, None, true, ctx)?;
            Ok(format!("Swift.min(Swift.max(Double({code}), 0.0), 1.0)"))
        }
        _ => Ok("1.0".to_string()),
    }
}

fn emit_scale_value_swift(
    ctx: &EmitCtx<'_>,
    val: &PropValue,
    env: &HashMap<&str, ValueType>,
) -> Result<String, CompileError> {
    match val {
        PropValue::Literal(LiteralValue::Int(i)) => Ok(format_number((*i as f64).max(0.0))),
        PropValue::Literal(LiteralValue::Float(f)) => Ok(format_number(f.max(0.0))),
        PropValue::Literal(LiteralValue::Percent(p)) => Ok(format_number((p / 100.0).max(0.0))),
        PropValue::Expr { expr, .. } => {
            let code = emit_expr(expr, env, None, true, ctx)?;
            Ok(format!("Swift.max(CGFloat({code}), 0.0)"))
        }
        _ => Ok("1.0".to_string()),
    }
}

fn as_swift_double(expr: String) -> String {
    if expr.starts_with("Double(") && expr.ends_with(')') {
        expr
    } else {
        format!("Double({expr})")
    }
}

fn emit_double_value_swift(
    ctx: &EmitCtx<'_>,
    val: &PropValue,
    env: &HashMap<&str, ValueType>,
) -> Result<String, CompileError> {
    match val {
        PropValue::Literal(LiteralValue::Int(i)) => Ok(format_number(*i as f64)),
        PropValue::Literal(LiteralValue::Float(f)) => Ok(format_number(*f)),
        PropValue::Expr { expr, .. } => {
            let code = emit_expr(expr, env, None, true, ctx)?;
            Ok(format!("Double({code})"))
        }
        _ => Ok("0.0".to_string()),
    }
}

fn emit_linear_gradient_swift(
    app: &App,
    grad: &refinel_core::LinearGradient,
) -> Result<String, CompileError> {
    let positions = grad.resolved_positions();
    let mut stops = Vec::with_capacity(grad.stops.len());
    for (stop, pos) in grad.stops.iter().zip(positions) {
        let color_expr = match &stop.color {
            refinel_core::GradientColor::Hex(hex) => {
                format!("RefinelTokens.hexColor({})", swift_string_literal(hex))
            }
            refinel_core::GradientColor::Token { name, .. } => {
                if app.tokens.find_color(name).is_none() {
                    return Err(CompileError::Internal(format!(
                        "unknown color token ':color/{name}'"
                    )));
                }
                format!("RefinelTokens.{}", token_ident(TokenCategory::Color, name))
            }
        };
        stops.push(format!(
            "Gradient.Stop(color: {color_expr}, location: {})",
            format_number(pos)
        ));
    }
    let ((sx, sy), (ex, ey)) = refinel_core::gradient_unit_points(grad.angle);
    Ok(format!(
        "LinearGradient(stops: [{}], startPoint: UnitPoint(x: {}, y: {}), endPoint: UnitPoint(x: {}, y: {}))",
        stops.join(", "),
        format_number(sx),
        format_number(sy),
        format_number(ex),
        format_number(ey)
    ))
}

fn emit_radial_gradient_swift(
    app: &App,
    grad: &refinel_core::RadialGradient,
) -> Result<String, CompileError> {
    let positions = grad.resolved_positions();
    let mut stops = Vec::with_capacity(grad.stops.len());
    for (stop, pos) in grad.stops.iter().zip(positions) {
        let color_expr = match &stop.color {
            refinel_core::GradientColor::Hex(hex) => {
                format!("RefinelTokens.hexColor({})", swift_string_literal(hex))
            }
            refinel_core::GradientColor::Token { name, .. } => {
                if app.tokens.find_color(name).is_none() {
                    return Err(CompileError::Internal(format!(
                        "unknown color token ':color/{name}'"
                    )));
                }
                format!("RefinelTokens.{}", token_ident(TokenCategory::Color, name))
            }
        };
        stops.push(format!(
            "Gradient.Stop(color: {color_expr}, location: {})",
            format_number(pos)
        ));
    }
    Ok(format!(
        "RefinelRadialGradientView(stops: [{}])",
        stops.join(", ")
    ))
}

fn bg_has_radial_gradient(node: &ViewNode) -> bool {
    matches!(
        node.prop("bg").map(|p| &p.value),
        Some(PropValue::RadialGradient(_))
    ) || node.states.iter().any(|s| {
        matches!(
            s.prop("bg").map(|p| &p.value),
            Some(PropValue::RadialGradient(_))
        )
    })
}

fn emit_bg_view_swift(app: &App, val: &PropValue) -> Result<String, CompileError> {
    match val {
        PropValue::RadialGradient(grad) => emit_radial_gradient_swift(app, grad),
        PropValue::LinearGradient(grad) => emit_linear_gradient_swift(app, grad),
        _ => emit_color_prop(app, val),
    }
}

fn emit_bg_shape_style_expr(
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
) -> Result<String, CompileError> {
    let has_gradient = matches!(
        node.prop("bg").map(|p| &p.value),
        Some(PropValue::LinearGradient(_))
    ) || node.states.iter().any(|s| {
        matches!(
            s.prop("bg").map(|p| &p.value),
            Some(PropValue::LinearGradient(_))
        )
    });
    let has_state_bg = node.states.iter().any(|s| s.prop("bg").is_some());
    let wrap_any = has_gradient && has_state_bg;
    let base = match node.prop("bg") {
        Some(bg) => emit_bg_fill_swift(ctx.app, &bg.value, wrap_any)?,
        None => {
            if wrap_any {
                "AnyShapeStyle(Color.clear)".to_string()
            } else {
                "Color.clear".to_string()
            }
        }
    };
    emit_stateful_expr(ctx, node, "bg", env, base, |v| {
        emit_bg_fill_swift(ctx.app, v, wrap_any)
    })
}

fn emit_background_view_builder_modifier(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    pad: &str,
    modifier_name: &str,
) -> Result<(), CompileError> {
    emit_background_view_builder_modifier_with_shape(out, ctx, node, env, pad, modifier_name, None)
}

fn emit_background_view_builder_modifier_with_shape(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    pad: &str,
    modifier_name: &str,
    bg_shape: Option<&str>,
) -> Result<(), CompileError> {
    let state_bgs: Vec<(&Expr, &PropValue)> = node
        .states
        .iter()
        .filter_map(|s| s.prop("bg").map(|p| (&s.condition, &p.value)))
        .collect();
    if state_bgs.is_empty() {
        let view_expr = match node.prop("bg") {
            Some(bg) => emit_bg_view_swift(ctx.app, &bg.value)?,
            None => "Color.clear".to_string(),
        };
        if let Some(shape) = bg_shape {
            let _ = writeln!(
                out,
                "{pad}.{modifier_name} {{ ({view_expr}).clipShape({shape}) }}"
            );
        } else {
            let _ = writeln!(out, "{pad}.{modifier_name} {{ {view_expr} }}");
        }
        return Ok(());
    }
    let _ = writeln!(out, "{pad}.{modifier_name} {{");
    let inner_pad = if bg_shape.is_some() {
        format!("{pad}        ")
    } else {
        format!("{pad}    ")
    };
    if bg_shape.is_some() {
        let _ = writeln!(out, "{pad}    Group {{");
    }
    for (idx, (cond, val)) in state_bgs.iter().rev().enumerate() {
        let cond_code = emit_expr(cond, env, Some(&ValueType::Bool), false, ctx)?;
        let view_expr = emit_bg_view_swift(ctx.app, val)?;
        let kw = if idx == 0 { "if" } else { "} else if" };
        let _ = writeln!(out, "{inner_pad}{kw} {cond_code} {{");
        let _ = writeln!(out, "{inner_pad}    {view_expr}");
    }
    let base_expr = match node.prop("bg") {
        Some(bg) => emit_bg_view_swift(ctx.app, &bg.value)?,
        None => "Color.clear".to_string(),
    };
    let _ = writeln!(out, "{inner_pad}}} else {{");
    let _ = writeln!(out, "{inner_pad}    {base_expr}");
    let _ = writeln!(out, "{inner_pad}}}");
    if let Some(shape) = bg_shape {
        let _ = writeln!(out, "{pad}    }}");
        let _ = writeln!(out, "{pad}    .clipShape({shape})");
    }
    let _ = writeln!(out, "{pad}}}");
    Ok(())
}

fn emit_bg_fill_swift(app: &App, val: &PropValue, wrap_any: bool) -> Result<String, CompileError> {
    let expr = match val {
        PropValue::LinearGradient(grad) => emit_linear_gradient_swift(app, grad)?,
        _ => emit_color_prop(app, val)?,
    };
    if wrap_any {
        Ok(format!("AnyShapeStyle({expr})"))
    } else {
        Ok(expr)
    }
}

fn emit_backdrop_blur_only_modifier(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    pad: &str,
) -> Result<(), CompileError> {
    emit_backdrop_blur_only_modifier_with_shape(out, ctx, node, env, pad, None)
}

fn emit_backdrop_blur_only_modifier_with_shape(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    pad: &str,
    bg_shape: Option<&str>,
) -> Result<(), CompileError> {
    if !node_has_prop_or_state(node, "backdrop-blur") {
        return Ok(());
    }
    let blur_val = emit_stateful_dimension_prop(ctx, node, "backdrop-blur", env, "0")?;
    let static_r = node.prop("backdrop-blur").and_then(|p| match &p.value {
        PropValue::Literal(LiteralValue::Int(i)) if node.states.is_empty() => Some(*i as f64),
        PropValue::Literal(LiteralValue::Float(f)) if node.states.is_empty() => Some(*f),
        _ => None,
    });
    if let Some(r) = static_r {
        if r > 0.0 {
            let mat = if r <= 8.0 {
                ".ultraThinMaterial"
            } else if r <= 16.0 {
                ".thinMaterial"
            } else if r <= 28.0 {
                ".regularMaterial"
            } else {
                ".thickMaterial"
            };
            if let Some(shape) = bg_shape {
                let _ = writeln!(out, "{pad}.background({mat}, in: {shape})");
            } else {
                let _ = writeln!(out, "{pad}.background({mat})");
            }
        }
    } else if let Some(shape) = bg_shape {
        let _ = writeln!(
            out,
            "{pad}.background({blur_val} > 0 ? AnyShapeStyle(.ultraThinMaterial) : AnyShapeStyle(Color.clear), in: {shape})"
        );
    } else {
        let _ = writeln!(
            out,
            "{pad}.background({blur_val} > 0 ? AnyShapeStyle(.ultraThinMaterial) : AnyShapeStyle(Color.clear))"
        );
    }
    Ok(())
}

fn swift_node_will_statically_clip(node: &ViewNode, always_clip: bool) -> bool {
    if node_has_prop_or_state(node, "clip") {
        if node.states.iter().any(|s| s.prop("clip").is_some()) {
            return false;
        }
        return matches!(
            node.prop("clip").map(|p| &p.value),
            Some(PropValue::Literal(LiteralValue::Bool(true)))
        );
    }
    always_clip
}

fn emit_background_modifiers(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    pad: &str,
) -> Result<(), CompileError> {
    let has_any_radius = node_has_prop_or_state(node, "radius") || node_has_uneven_radius(node);
    let shape = if has_any_radius && !swift_node_will_statically_clip(node, false) {
        Some(emit_corner_shape_swift(ctx, node, env, "0")?)
    } else {
        None
    };
    emit_background_modifiers_with_shape(out, ctx, node, env, pad, shape.as_deref())
}

fn emit_background_modifiers_with_shape(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    pad: &str,
    bg_shape: Option<&str>,
) -> Result<(), CompileError> {
    emit_backdrop_blur_only_modifier_with_shape(out, ctx, node, env, pad, bg_shape)?;

    if !node_has_prop_or_state(node, "bg") {
        return Ok(());
    }
    if bg_has_radial_gradient(node) {
        return emit_background_view_builder_modifier_with_shape(
            out,
            ctx,
            node,
            env,
            pad,
            "background",
            bg_shape,
        );
    }
    let bg_expr = emit_bg_shape_style_expr(ctx, node, env)?;
    if let Some(shape) = bg_shape {
        let _ = writeln!(out, "{pad}.background({bg_expr}, in: {shape})");
    } else {
        let _ = writeln!(out, "{pad}.background({bg_expr})");
    }
    Ok(())
}

fn node_has_uneven_radius(node: &ViewNode) -> bool {
    [
        "radius-top",
        "radius-bottom",
        "radius-top-left",
        "radius-top-right",
        "radius-bottom-right",
        "radius-bottom-left",
    ]
    .iter()
    .any(|name| node_has_prop_or_state(node, name))
}

fn emit_corner_shape_swift(
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    default_radius: &str,
) -> Result<String, CompileError> {
    if !node_has_uneven_radius(node) {
        let rad = emit_stateful_dimension_prop(ctx, node, "radius", env, default_radius)?;
        return Ok(format!(
            "RoundedRectangle(cornerRadius: {rad}, style: .continuous)"
        ));
    }
    let base_r = emit_stateful_dimension_prop(ctx, node, "radius", env, default_radius)?;
    let top_r = if node_has_prop_or_state(node, "radius-top") {
        emit_stateful_dimension_prop(ctx, node, "radius-top", env, &base_r)?
    } else {
        base_r.clone()
    };
    let bottom_r = if node_has_prop_or_state(node, "radius-bottom") {
        emit_stateful_dimension_prop(ctx, node, "radius-bottom", env, &base_r)?
    } else {
        base_r
    };
    let tl = if node_has_prop_or_state(node, "radius-top-left") {
        emit_stateful_dimension_prop(ctx, node, "radius-top-left", env, &top_r)?
    } else {
        top_r.clone()
    };
    let tr = if node_has_prop_or_state(node, "radius-top-right") {
        emit_stateful_dimension_prop(ctx, node, "radius-top-right", env, &top_r)?
    } else {
        top_r
    };
    let br = if node_has_prop_or_state(node, "radius-bottom-right") {
        emit_stateful_dimension_prop(ctx, node, "radius-bottom-right", env, &bottom_r)?
    } else {
        bottom_r.clone()
    };
    let bl = if node_has_prop_or_state(node, "radius-bottom-left") {
        emit_stateful_dimension_prop(ctx, node, "radius-bottom-left", env, &bottom_r)?
    } else {
        bottom_r
    };
    Ok(format!(
        "UnevenRoundedRectangle(topLeadingRadius: {tl}, bottomLeadingRadius: {bl}, bottomTrailingRadius: {br}, topTrailingRadius: {tr}, style: .continuous)"
    ))
}

fn emit_clip_shape_modifier(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    pad: &str,
    always_clip: bool,
    default_radius: &str,
) -> Result<(), CompileError> {
    let has_clip_prop = node_has_prop_or_state(node, "clip");
    if !always_clip && !has_clip_prop {
        return Ok(());
    }
    let shape = emit_corner_shape_swift(ctx, node, env, default_radius)?;
    if has_clip_prop {
        let static_clip = if node.states.iter().any(|s| s.prop("clip").is_some()) {
            None
        } else {
            match node.prop("clip").map(|p| &p.value) {
                Some(PropValue::Literal(LiteralValue::Bool(b))) => Some(*b),
                _ => None,
            }
        };
        match static_clip {
            Some(true) => {
                let _ = writeln!(out, "{pad}.clipShape({shape})");
            }
            Some(false) => {}
            None => {
                let clip_expr = emit_stateful_bool_prop(ctx, node, "clip", env, always_clip)?;
                let _ = writeln!(
                    out,
                    "{pad}.modifier(RefinelConditionalClipModifier(enabled: {clip_expr}, shape: {shape}))"
                );
            }
        }
        return Ok(());
    }
    if always_clip {
        let _ = writeln!(out, "{pad}.clipShape({shape})");
    }
    Ok(())
}

fn emit_stroke_style_swift(style_kw: &str, width_expr: &str) -> String {
    match style_kw {
        "dashed" => format!(
            "StrokeStyle(lineWidth: {width_expr}, lineCap: .butt, dash: [Swift.max(CGFloat({width_expr}) * 4, 6), Swift.max(CGFloat({width_expr}) * 3, 4)])"
        ),
        "dotted" => format!(
            "StrokeStyle(lineWidth: {width_expr}, lineCap: .round, dash: [0.01, Swift.max(CGFloat({width_expr}) * 2.5, 4)])"
        ),
        _ => format!("StrokeStyle(lineWidth: {width_expr})"),
    }
}

fn emit_border_overlay(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    pad: &str,
    default_radius: &str,
) -> Result<(), CompileError> {
    let has_per_side = [
        "border-top",
        "border-right",
        "border-bottom",
        "border-left",
    ]
    .iter()
    .any(|name| node_has_prop_or_state(node, name));
    let has_uniform = node_has_prop_or_state(node, "border");
    if !has_uniform && !has_per_side {
        return Ok(());
    }
    let border_style_kw = prop_keyword(node, "border-style").unwrap_or("solid");
    let is_styled = matches!(border_style_kw, "dashed" | "dotted");
    let default_color = if is_styled { "Color.primary" } else { ".primary" };
    let color = emit_stateful_color_prop(ctx, node, "border-color", env, default_color)?;
    if !has_per_side {
        let width = emit_stateful_dimension_prop(ctx, node, "border", env, "0")?;
        let shape = emit_corner_shape_swift(ctx, node, env, default_radius)?;
        if is_styled {
            let stroke_style = emit_stroke_style_swift(border_style_kw, &width);
            let _ = writeln!(
                out,
                "{pad}.overlay({shape}.strokeBorder({color}, style: {stroke_style}))"
            );
        } else {
            let _ = writeln!(
                out,
                "{pad}.overlay({shape}.strokeBorder({color}, lineWidth: {width}))"
            );
        }
        return Ok(());
    }
    let base_w = if has_uniform {
        emit_stateful_dimension_prop(ctx, node, "border", env, "0")?
    } else {
        "0".to_string()
    };
    let side_expr = |side: &str| -> Result<String, CompileError> {
        if node_has_prop_or_state(node, side) {
            emit_stateful_dimension_prop(ctx, node, side, env, &base_w)
        } else {
            Ok(base_w.clone())
        }
    };
    let top_w = side_expr("border-top")?;
    let right_w = side_expr("border-right")?;
    let bottom_w = side_expr("border-bottom")?;
    let left_w = side_expr("border-left")?;
    if !is_styled {
        let has_any_radius = node_has_prop_or_state(node, "radius") || node_has_uneven_radius(node);
        if has_any_radius {
            let shape = emit_corner_shape_swift(ctx, node, env, default_radius)?;
            // Group non-zero sides sharing the same width expression so rounded
            // partial borders (e.g. decomposed circular spinners) follow the curve.
            let mut groups: Vec<(String, [bool; 4])> = Vec::new();
            for (idx, w) in [&top_w, &right_w, &bottom_w, &left_w].into_iter().enumerate() {
                if w == "0" {
                    continue;
                }
                if let Some((_, flags)) = groups.iter_mut().find(|(gw, _)| gw == w) {
                    flags[idx] = true;
                } else {
                    let mut flags = [false; 4];
                    flags[idx] = true;
                    groups.push((w.clone(), flags));
                }
            }
            for (w, [t, r, b, l]) in groups {
                if t && r && b && l {
                    let _ = writeln!(
                        out,
                        "{pad}.overlay({shape}.strokeBorder({color}, lineWidth: {w}))"
                    );
                } else {
                    let _ = writeln!(
                        out,
                        "{pad}.overlay({shape}.strokeBorder({color}, lineWidth: {w}).mask(RefinelBorderSideMask(top: {t}, right: {r}, bottom: {b}, left: {l})).allowsHitTesting(false))"
                    );
                }
            }
            return Ok(());
        }
        if top_w != "0" {
            let _ = writeln!(
                out,
                "{pad}.overlay(alignment: .top) {{ Rectangle().fill({color}).frame(height: {top_w}) }}"
            );
        }
        if bottom_w != "0" {
            let _ = writeln!(
                out,
                "{pad}.overlay(alignment: .bottom) {{ Rectangle().fill({color}).frame(height: {bottom_w}) }}"
            );
        }
        if left_w != "0" {
            let _ = writeln!(
                out,
                "{pad}.overlay(alignment: .leading) {{ Rectangle().fill({color}).frame(width: {left_w}) }}"
            );
        }
        if right_w != "0" {
            let _ = writeln!(
                out,
                "{pad}.overlay(alignment: .trailing) {{ Rectangle().fill({color}).frame(width: {right_w}) }}"
            );
        }
        return Ok(());
    }
    if top_w != "0" {
        let st = emit_stroke_style_swift(border_style_kw, &top_w);
        let _ = writeln!(
            out,
            "{pad}.overlay(alignment: .top) {{ Canvas {{ __c, __s in var __p = Path(); __p.move(to: CGPoint(x: 0, y: __s.height / 2)); __p.addLine(to: CGPoint(x: __s.width, y: __s.height / 2)); __c.stroke(__p, with: .color({color}), style: {st}) }}.frame(height: {top_w}).allowsHitTesting(false) }}"
        );
    }
    if bottom_w != "0" {
        let st = emit_stroke_style_swift(border_style_kw, &bottom_w);
        let _ = writeln!(
            out,
            "{pad}.overlay(alignment: .bottom) {{ Canvas {{ __c, __s in var __p = Path(); __p.move(to: CGPoint(x: 0, y: __s.height / 2)); __p.addLine(to: CGPoint(x: __s.width, y: __s.height / 2)); __c.stroke(__p, with: .color({color}), style: {st}) }}.frame(height: {bottom_w}).allowsHitTesting(false) }}"
        );
    }
    if left_w != "0" {
        let st = emit_stroke_style_swift(border_style_kw, &left_w);
        let _ = writeln!(
            out,
            "{pad}.overlay(alignment: .leading) {{ Canvas {{ __c, __s in var __p = Path(); __p.move(to: CGPoint(x: __s.width / 2, y: 0)); __p.addLine(to: CGPoint(x: __s.width / 2, y: __s.height)); __c.stroke(__p, with: .color({color}), style: {st}) }}.frame(width: {left_w}).allowsHitTesting(false) }}"
        );
    }
    if right_w != "0" {
        let st = emit_stroke_style_swift(border_style_kw, &right_w);
        let _ = writeln!(
            out,
            "{pad}.overlay(alignment: .trailing) {{ Canvas {{ __c, __s in var __p = Path(); __p.move(to: CGPoint(x: __s.width / 2, y: 0)); __p.addLine(to: CGPoint(x: __s.width / 2, y: __s.height)); __c.stroke(__p, with: .color({color}), style: {st}) }}.frame(width: {right_w}).allowsHitTesting(false) }}"
        );
    }
    Ok(())
}

fn emit_visual_effects_modifiers(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    pad: &str,
) -> Result<(), CompileError> {
    if node_has_prop_or_state(node, "blur") {
        let blur = emit_stateful_dimension_prop(ctx, node, "blur", env, "0")?;
        let _ = writeln!(out, "{pad}.blur(radius: {blur})");
    }
    if node_has_prop_or_state(node, "opacity") {
        let base = match node.prop("opacity") {
            Some(p) => emit_opacity_value_swift(ctx, &p.value, env)?,
            None => "1.0".to_string(),
        };
        let op = emit_stateful_expr(ctx, node, "opacity", env, base, |v| {
            emit_opacity_value_swift(ctx, v, env)
        })?;
        let _ = writeln!(out, "{pad}.opacity({op})");
    }
    if node_has_prop_or_state(node, "scale") {
        let base = match node.prop("scale") {
            Some(p) => emit_scale_value_swift(ctx, &p.value, env)?,
            None => "1.0".to_string(),
        };
        let sc = emit_stateful_expr(ctx, node, "scale", env, base, |v| {
            emit_scale_value_swift(ctx, v, env)
        })?;
        let _ = writeln!(out, "{pad}.scaleEffect({sc})");
    }
    if node_has_prop_or_state(node, "rotate") {
        let base = match node.prop("rotate") {
            Some(p) => emit_double_value_swift(ctx, &p.value, env)?,
            None => "0.0".to_string(),
        };
        let rot = emit_stateful_expr(ctx, node, "rotate", env, base, |v| {
            emit_double_value_swift(ctx, v, env)
        })?;
        let _ = writeln!(out, "{pad}.rotationEffect(.degrees({rot}))");
    }
    let has_offset_x = node_has_prop_or_state(node, "offset-x");
    let has_offset_y = node_has_prop_or_state(node, "offset-y");
    if has_offset_x || has_offset_y {
        let ox = if has_offset_x {
            emit_stateful_dimension_prop(ctx, node, "offset-x", env, "0")?
        } else {
            "0".to_string()
        };
        let oy = if has_offset_y {
            emit_stateful_dimension_prop(ctx, node, "offset-y", env, "0")?
        } else {
            "0".to_string()
        };
        let _ = writeln!(out, "{pad}.offset(x: {ox}, y: {oy})");
    }
    if node_has_prop_or_state(node, "z-index") {
        let base = match node.prop("z-index") {
            Some(p) => emit_double_value_swift(ctx, &p.value, env)?,
            None => "0.0".to_string(),
        };
        let z = emit_stateful_expr(ctx, node, "z-index", env, base, |v| {
            emit_double_value_swift(ctx, v, env)
        })?;
        let _ = writeln!(out, "{pad}.zIndex({z})");
    }
    emit_swift_a11y_modifiers(out, ctx, node, env, pad)?;
    Ok(())
}

fn emit_swift_a11y_modifiers(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    pad: &str,
) -> Result<(), CompileError> {
    if node_has_prop_or_state(node, "a11y-label") {
        let label = emit_stateful_string_prop(ctx, node, "a11y-label", env, "\"\"")?;
        let _ = writeln!(out, "{pad}.accessibilityLabel({label})");
    }
    if node_has_prop_or_state(node, "a11y-hidden") {
        let hidden = emit_stateful_bool_prop(ctx, node, "a11y-hidden", env, false)?;
        let _ = writeln!(out, "{pad}.accessibilityHidden({hidden})");
    }
    if let Some(role_kw) = prop_keyword(node, "a11y-role") {
        let trait_expr = match role_kw {
            "header" => Some(".isHeader"),
            "button" => Some(".isButton"),
            "image" => Some(".isImage"),
            _ => None,
        };
        if let Some(tr) = trait_expr {
            let _ = writeln!(out, "{pad}.accessibilityAddTraits({tr})");
        }
    }
    Ok(())
}

fn emit_swift_typography_modifiers(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    pad: &str,
    size_expr: &str,
) -> Result<(), CompileError> {
    if node_has_prop_or_state(node, "line-height") {
        let emit_lh = |v: &PropValue| -> Result<String, CompileError> {
            match v {
                PropValue::Literal(LiteralValue::Percent(p)) => {
                    Ok(format!("(CGFloat({size_expr}) * {})", format_number(p / 100.0)))
                }
                _ => emit_dimension_prop(ctx, v, env),
            }
        };
        let base = match node.prop("line-height") {
            Some(p) => emit_lh(&p.value)?,
            None => format!("(CGFloat({size_expr}) * 1.2)"),
        };
        let lh = emit_stateful_expr(ctx, node, "line-height", env, base, emit_lh)?;
        let _ = writeln!(
            out,
            "{pad}.lineSpacing(Swift.max(0, CGFloat({lh}) - CGFloat({size_expr}) * 1.2))"
        );
    }
    if node_has_prop_or_state(node, "letter-spacing") {
        let base = match node.prop("letter-spacing") {
            Some(p) => emit_double_value_swift(ctx, &p.value, env)?,
            None => "0.0".to_string(),
        };
        let ls = emit_stateful_expr(ctx, node, "letter-spacing", env, base, |v| {
            emit_double_value_swift(ctx, v, env)
        })?;
        let _ = writeln!(out, "{pad}.tracking(CGFloat({ls}))");
    }
    if node_has_prop_or_state(node, "underline") {
        let ul = emit_stateful_bool_prop(ctx, node, "underline", env, false)?;
        let _ = writeln!(out, "{pad}.underline({ul})");
    }
    if node_has_prop_or_state(node, "strikethrough") {
        let st = emit_stateful_bool_prop(ctx, node, "strikethrough", env, false)?;
        let _ = writeln!(out, "{pad}.strikethrough({st})");
    }
    if node_has_prop_or_state(node, "italic") {
        let it = emit_stateful_bool_prop(ctx, node, "italic", env, false)?;
        let _ = writeln!(out, "{pad}.italic({it})");
    }
    if node_has_prop_or_state(node, "tabular-nums") {
        let static_val = if node.states.iter().any(|s| s.prop("tabular-nums").is_some()) {
            None
        } else {
            match node.prop("tabular-nums").map(|p| &p.value) {
                Some(PropValue::Literal(LiteralValue::Bool(b))) => Some(*b),
                _ => None,
            }
        };
        match static_val {
            Some(true) => {
                let _ = writeln!(out, "{pad}.monospacedDigit()");
            }
            Some(false) => {}
            None => {
                let tn = emit_stateful_bool_prop(ctx, node, "tabular-nums", env, false)?;
                let _ = writeln!(out, "{pad}.modifier(RefinelTabularNumsModifier(enabled: {tn}))");
            }
        }
    }
    Ok(())
}

fn emit_swift_span_append(
    buf: &mut String,
    ctx: &EmitCtx<'_>,
    parent: &ViewNode,
    child: &ViewNode,
    env: &HashMap<&str, ValueType>,
    parent_size: &str,
    parent_fg: &str,
) -> Result<(), CompileError> {
    match child.kind {
        ViewKind::Span => {
            let raw_text_expr = emit_stateful_string_prop(ctx, child, "value", env, "\"\"")?;
            let text_expr = if node_has_prop_or_state(child, "text-transform") {
                apply_swift_text_transform(ctx, child, env, raw_text_expr)?
            } else {
                apply_swift_text_transform(ctx, parent, env, raw_text_expr)?
            };
            buf.push_str("do { ");
            let span_has_italic = node_has_prop_or_state(child, "italic");
            let span_has_tabular = node_has_prop_or_state(child, "tabular-nums");
            let mutates_seg = child.prop("font").is_some()
                || child.prop("weight").is_some()
                || child.prop("size").is_some()
                || span_has_italic
                || span_has_tabular
                || node_has_prop_or_state(child, "color")
                || node_has_prop_or_state(child, "opacity")
                || node_has_prop_or_state(child, "bg")
                || node_has_prop_or_state(child, "letter-spacing")
                || node_has_prop_or_state(child, "underline")
                || node_has_prop_or_state(child, "strikethrough");
            let seg_kw = if mutates_seg { "var" } else { "let" };
            let _ = write!(buf, "{seg_kw} __seg = AttributedString({text_expr}); ");
            let span_size = if node_has_prop_or_state(child, "size") {
                emit_stateful_dimension_prop(ctx, child, "size", env, parent_size)?
            } else {
                parent_size.to_string()
            };
            if child.prop("font").is_some()
                || child.prop("weight").is_some()
                || child.prop("size").is_some()
                || span_has_italic
                || span_has_tabular
            {
                let mut merged = child.clone();
                if merged.prop("font").is_none()
                    && let Some(pf) = parent.prop("font")
                {
                    merged.props.push(pf.clone());
                }
                if merged.prop("weight").is_none()
                    && let Some(pw) = parent.prop("weight")
                {
                    merged.props.push(pw.clone());
                }
                let f_expr = emit_font_expr(&merged, &span_size, "regular");
                if span_has_italic || span_has_tabular {
                    let _ = write!(buf, "var __segFont: Font = {f_expr}; ");
                    if span_has_italic {
                        let it = emit_stateful_bool_prop(ctx, child, "italic", env, false)?;
                        let _ = write!(buf, "if {it} {{ __segFont = __segFont.italic() }}; ");
                    }
                    if span_has_tabular {
                        let tn = emit_stateful_bool_prop(ctx, child, "tabular-nums", env, false)?;
                        let _ = write!(buf, "if {tn} {{ __segFont = __segFont.monospacedDigit() }}; ");
                    }
                    buf.push_str("__seg.font = __segFont; ");
                } else {
                    let _ = write!(buf, "__seg.font = {f_expr}; ");
                }
            }
            if node_has_prop_or_state(child, "color") || node_has_prop_or_state(child, "opacity") {
                let mut col = if node_has_prop_or_state(child, "color") {
                    emit_stateful_color_prop(ctx, child, "color", env, parent_fg)?
                } else {
                    parent_fg.to_string()
                };
                if node_has_prop_or_state(child, "opacity") {
                    let base = match child.prop("opacity") {
                        Some(p) => emit_opacity_value_swift(ctx, &p.value, env)?,
                        None => "1.0".to_string(),
                    };
                    let op = emit_stateful_expr(ctx, child, "opacity", env, base, |v| {
                        emit_opacity_value_swift(ctx, v, env)
                    })?;
                    col = format!("({col}).opacity({op})");
                }
                let _ = write!(buf, "__seg.foregroundColor = {col}; ");
            }
            if node_has_prop_or_state(child, "bg") {
                let bg = emit_stateful_color_prop(ctx, child, "bg", env, ".clear")?;
                let _ = write!(buf, "__seg.backgroundColor = {bg}; ");
            }
            if node_has_prop_or_state(child, "letter-spacing") {
                let base = match child.prop("letter-spacing") {
                    Some(p) => emit_double_value_swift(ctx, &p.value, env)?,
                    None => "0.0".to_string(),
                };
                let ls = emit_stateful_expr(ctx, child, "letter-spacing", env, base, |v| {
                    emit_double_value_swift(ctx, v, env)
                })?;
                let _ = write!(buf, "__seg.kern = CGFloat({ls}); ");
            }
            if node_has_prop_or_state(child, "underline") {
                let ul = emit_stateful_bool_prop(ctx, child, "underline", env, false)?;
                let _ = write!(buf, "if {ul} {{ __seg.underlineStyle = .single }}; ");
            }
            if node_has_prop_or_state(child, "strikethrough") {
                let st = emit_stateful_bool_prop(ctx, child, "strikethrough", env, false)?;
                let _ = write!(buf, "if {st} {{ __seg.strikethroughStyle = .single }}; ");
            }
            buf.push_str("__out.append(__seg) }; ");
            Ok(())
        }
        ViewKind::If => {
            if let Some(cond) = &child.condition {
                let cond_code = emit_expr(cond, env, Some(&ValueType::Bool), false, ctx)?;
                let _ = write!(buf, "if {cond_code} {{ ");
                if let Some(then_child) = child.children.first() {
                    emit_swift_span_append(buf, ctx, parent, then_child, env, parent_size, parent_fg)?;
                }
                buf.push_str("} ");
                if let Some(else_child) = child.children.get(1) {
                    buf.push_str("else { ");
                    emit_swift_span_append(buf, ctx, parent, else_child, env, parent_size, parent_fg)?;
                    buf.push_str("}; ");
                }
            }
            Ok(())
        }
        ViewKind::For => {
            if let Some(fl) = &child.for_loop
                && let Some(body) = child.children.first()
            {
                let items_code = emit_expr(&fl.items, env, None, true, ctx)?;
                let item_ident = swift_ident(&fl.item_name);
                let mut loop_env = env.clone();
                if let Some(ValueType::List(elem_ty)) =
                    infer_expr_type(ctx.app, ctx.screen, &fl.items, env, None)
                {
                    loop_env.insert(fl.item_name.as_str(), *elem_ty);
                }
                let _ = write!(buf, "for {item_ident} in {items_code} {{ ");
                emit_swift_span_append(buf, ctx, parent, body, &loop_env, parent_size, parent_fg)?;
                buf.push_str("}; ");
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

fn emit_swift_rich_text_expr(
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    parent_size: &str,
    parent_fg: &str,
) -> Result<String, CompileError> {
    let mut buf = String::from("{ () -> AttributedString in var __out = AttributedString(); ");
    if let Some(val_prop) = node.prop("value") {
        let raw_val = emit_string_prop(ctx, &val_prop.value, env)?;
        let val_code = apply_swift_text_transform(ctx, node, env, raw_val)?;
        let _ = write!(buf, "__out.append(AttributedString({val_code})); ");
    }
    for child in &node.children {
        emit_swift_span_append(&mut buf, ctx, node, child, env, parent_size, parent_fg)?;
    }
    buf.push_str("return __out }()");
    Ok(buf)
}

fn emit_shadow_modifier(
    out: &mut String,
    ctx: &EmitCtx<'_>,
    node: &ViewNode,
    env: &HashMap<&str, ValueType>,
    pad: &str,
    default_radius: &str,
) -> Result<(), CompileError> {
    let has_spread = node_has_prop_or_state(node, "shadow-spread");
    let has_structured = node_has_prop_or_state(node, "shadow-color")
        || node_has_prop_or_state(node, "shadow-x")
        || node_has_prop_or_state(node, "shadow-y")
        || node_has_prop_or_state(node, "shadow-blur")
        || has_spread;
    if has_structured {
        let color_expr = if node_has_prop_or_state(node, "shadow-color") {
            emit_stateful_color_prop(ctx, node, "shadow-color", env, "Color.black.opacity(0.2)")?
        } else if let Some(prop) = node.prop("shadow") {
            let alpha_expr = match &prop.value {
                PropValue::Literal(LiteralValue::Int(i)) => {
                    format_number(refinel_core::shadow_alpha(*i as f64))
                }
                PropValue::Literal(LiteralValue::Float(f)) => {
                    format_number(refinel_core::shadow_alpha(*f))
                }
                PropValue::Expr { expr, .. } => {
                    let code = emit_expr(expr, env, None, true, ctx)?;
                    format!("Swift.min(Swift.max(Double({code}) / 100.0, 0.0), 1.0)")
                }
                _ => "0.2".to_string(),
            };
            format!("Color.black.opacity({alpha_expr})")
        } else {
            "Color.black.opacity(0.2)".to_string()
        };
        let x_expr = emit_stateful_dimension_prop(ctx, node, "shadow-x", env, "0")?;
        let default_y = format_number(refinel_core::SHADOW_OFFSET_Y);
        let y_expr = emit_stateful_dimension_prop(ctx, node, "shadow-y", env, &default_y)?;
        let default_blur = format_number(refinel_core::SHADOW_BLUR_RADIUS);
        let blur_raw = emit_stateful_dimension_prop(ctx, node, "shadow-blur", env, &default_blur)?;
        let blur_expr = if node
            .prop("shadow-blur")
            .is_some_and(|p| matches!(p.value, PropValue::Expr { .. }))
            || node.states.iter().any(|s| s.prop("shadow-blur").is_some())
        {
            format!("Swift.max(0, CGFloat({blur_raw}))")
        } else {
            blur_raw
        };
        let static_spread_is_zero = if !has_spread {
            true
        } else if node.states.iter().any(|s| s.prop("shadow-spread").is_some()) {
            false
        } else {
            match node.prop("shadow-spread").map(|p| &p.value) {
                Some(PropValue::Literal(LiteralValue::Int(0))) => true,
                Some(PropValue::Literal(LiteralValue::Float(f))) => f.abs() < 1e-6,
                _ => false,
            }
        };
        if static_spread_is_zero {
            let _ = writeln!(
                out,
                "{pad}.shadow(color: {color_expr}, radius: {blur_expr}, x: {x_expr}, y: {y_expr})"
            );
        } else {
            let spread_expr = emit_stateful_dimension_prop(ctx, node, "shadow-spread", env, "0")?;
            let shape = emit_corner_shape_swift(ctx, node, env, default_radius)?;
            let _ = writeln!(out, "{pad}.background {{");
            let _ = writeln!(out, "{pad}    {shape}");
            let _ = writeln!(out, "{pad}        .fill({color_expr})");
            let _ = writeln!(out, "{pad}        .padding(-CGFloat({spread_expr}))");
            let _ = writeln!(out, "{pad}        .blur(radius: CGFloat({blur_expr}))");
            let _ = writeln!(out, "{pad}        .offset(x: CGFloat({x_expr}), y: CGFloat({y_expr}))");
            let _ = writeln!(out, "{pad}        .allowsHitTesting(false)");
            let _ = writeln!(out, "{pad}}}");
        }
        return Ok(());
    }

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
    let flex_fill_w =
        ctx.parent_flex_axis == Some(FlexAxis::Horizontal) && node.prop("flex").is_some();
    let flex_fill_h =
        ctx.parent_flex_axis == Some(FlexAxis::Vertical) && node.prop("flex").is_some();
    let width_fill = flex_fill_w
        || node.prop("width").is_some_and(|p| p.is_fill())
        || (node.kind == ViewKind::Grid && node.prop("width").is_none());
    let height_fill = flex_fill_h || node.prop("height").is_some_and(|p| p.is_fill());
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

fn swift_pattern_binding_name(pattern: &Pattern) -> Option<&str> {
    match pattern {
        Pattern::Binding(name, _) => Some(name.as_str()),
        Pattern::Some { inner, .. }
        | Pattern::Ok { inner, .. }
        | Pattern::Err { inner, .. } => inner.binding_name(),
        Pattern::EnumVariant {
            payload: Some(inner),
            ..
        } => inner.binding_name(),
        _ => None,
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
            let is_locally_shadowed = ctx.in_pure_fn
                || ctx.local_names.contains(&name.as_str())
                || ctx.screen.is_some_and(|s| {
                    s.states.iter().any(|st| st.name == *name)
                        || s.derived.iter().any(|d| d.name == *name)
                        || s.params.iter().any(|p| p.name == *name)
                });
            if !is_locally_shadowed {
                if let Some(prefix) = ctx.shared_store_prefix
                    && (ctx.app.find_state(name).is_some() || ctx.app.find_derived(name).is_some())
                {
                    return Ok(format!("{prefix}{ident}"));
                }
                if ctx.screen.is_some() && ctx.app.find_derived(name).is_some() {
                    return Ok(format!("refinelStore.{ident}"));
                }
            }
            Ok(ident)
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
            let mut local_names: Vec<&str> = ctx.local_names.to_vec();
            let mut stmts = Vec::with_capacity(bindings.len() + 1);
            for b in bindings {
                let cur_ctx = EmitCtx {
                    local_names: &local_names,
                    ..*ctx
                };
                let b_ty = infer_expr_type(ctx.app, ctx.screen, &b.value, &local_env, None);
                let b_code = emit_expr(&b.value, &local_env, b_ty.as_ref(), true, &cur_ctx)?;
                stmts.push(format!("let {} = {b_code}", swift_ident(&b.name)));
                if let Some(ty) = b_ty {
                    local_env.insert(b.name.as_str(), ty);
                }
                local_names.push(b.name.as_str());
            }
            let body_ctx = EmitCtx {
                local_names: &local_names,
                ..*ctx
            };
            let ret_ty = expected
                .cloned()
                .or_else(|| infer_expr_type(ctx.app, ctx.screen, body, &local_env, None));
            let body_code = emit_expr_coerced(body, &local_env, ret_ty.as_ref(), &body_ctx)?;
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
                let mut arm_locals: Vec<&str> = ctx.local_names.to_vec();
                let pat =
                    emit_swift_pattern(&arm.pattern, scrut_ty.as_ref(), &mut arm_env, ctx.app);
                let suppress = swift_pattern_binding_name(&arm.pattern)
                    .map(|name| {
                        arm_locals.push(name);
                        format!("_ = {}; ", swift_ident(name))
                    })
                    .unwrap_or_default();
                let arm_ctx = EmitCtx {
                    local_names: &arm_locals,
                    ..*ctx
                };
                let body_code = emit_expr_coerced(&arm.body, &arm_env, ret_ty.as_ref(), &arm_ctx)?;
                cases.push(format!("{pat} {suppress}return {body_code}"));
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
                        let other_ty = infer_expr_type(ctx.app, ctx.screen, other, env, None);
                        if matches!(other_ty, Some(ValueType::Bool)) {
                            let _ = write!(out, "\\(String({inner}))");
                        } else {
                            let _ = write!(out, "\\({inner})");
                        }
                    }
                }
            }
            out.push('"');
            Ok(out)
        }
        Expr::InteractionQuery {
            kind, target_id, ..
        } => {
            let target_expr = match target_id {
                Some(tid) => emit_swift_view_id(tid, ctx.loop_entries),
                None => ctx
                    .current_view_id_expr
                    .map(ToOwned::to_owned)
                    .unwrap_or_else(|| "\"\"".to_string()),
            };
            let s = match kind {
                refinel_core::InteractionQueryKind::Hovered => {
                    format!("__refinelHovered.contains({target_expr})")
                }
                refinel_core::InteractionQueryKind::Pressed => {
                    format!("__refinelPressed.contains({target_expr})")
                }
                refinel_core::InteractionQueryKind::Focused => {
                    format!("(__refinelFocused == {target_expr})")
                }
            };
            Ok(s)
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
            "http/put-json" => {
                if args.len() < 2 || args.len() > 3 {
                    return Err(CompileError::Internal(
                        "http/put-json expects a URL, a JSON body, and optional headers"
                            .to_string(),
                    ));
                }
                let (Some(url), Some(body)) = (args.first(), args.get(1)) else {
                    return Err(CompileError::Internal(
                        "http/put-json requires 2 arguments".to_string(),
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
                        "RefinelHttp.putJson({url_code}, {body_code}, headers: {headers_code})"
                    )
                } else {
                    format!("RefinelHttp.putJson({url_code}, {body_code})")
                };
                Ok(if ctx.auto_await {
                    format!("await {call}")
                } else {
                    call
                })
            }
            "http/patch-json" => {
                if args.len() < 2 || args.len() > 3 {
                    return Err(CompileError::Internal(
                        "http/patch-json expects a URL, a JSON body, and optional headers"
                            .to_string(),
                    ));
                }
                let (Some(url), Some(body)) = (args.first(), args.get(1)) else {
                    return Err(CompileError::Internal(
                        "http/patch-json requires 2 arguments".to_string(),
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
                        "RefinelHttp.patchJson({url_code}, {body_code}, headers: {headers_code})"
                    )
                } else {
                    format!("RefinelHttp.patchJson({url_code}, {body_code})")
                };
                Ok(if ctx.auto_await {
                    format!("await {call}")
                } else {
                    call
                })
            }
            "http/delete" => {
                if args.is_empty() || args.len() > 2 {
                    return Err(CompileError::Internal(
                        "http/delete expects a URL and optional headers".to_string(),
                    ));
                }
                let arg0 = args.first().ok_or_else(|| {
                    CompileError::Internal("http/delete requires 1 argument".to_string())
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
                    format!("RefinelHttp.delete({url_code}, headers: {headers_code})")
                } else {
                    format!("RefinelHttp.delete({url_code})")
                };
                Ok(if ctx.auto_await {
                    format!("await {call}")
                } else {
                    call
                })
            }
            "storage/get" => {
                let arg0 = args.first().ok_or_else(|| {
                    CompileError::Internal("storage/get requires 1 argument".to_string())
                })?;
                let key_code = emit_expr(arg0, env, Some(&ValueType::String), true, ctx)?;
                let call = format!("RefinelStorage.get({key_code})");
                Ok(if ctx.auto_await {
                    format!("await {call}")
                } else {
                    call
                })
            }
            "storage/set" => {
                let (Some(key), Some(val)) = (args.first(), args.get(1)) else {
                    return Err(CompileError::Internal(
                        "storage/set requires 2 arguments".to_string(),
                    ));
                };
                let key_code = emit_expr(key, env, Some(&ValueType::String), true, ctx)?;
                let val_code = emit_expr(val, env, Some(&ValueType::String), true, ctx)?;
                let call = format!("RefinelStorage.set({key_code}, {val_code})");
                Ok(if ctx.auto_await {
                    format!("await {call}")
                } else {
                    call
                })
            }
            "storage/remove" => {
                let arg0 = args.first().ok_or_else(|| {
                    CompileError::Internal("storage/remove requires 1 argument".to_string())
                })?;
                let key_code = emit_expr(arg0, env, Some(&ValueType::String), true, ctx)?;
                let call = format!("RefinelStorage.remove({key_code})");
                Ok(if ctx.auto_await {
                    format!("await {call}")
                } else {
                    call
                })
            }
            "url/open" => {
                let arg0 = args.first().ok_or_else(|| {
                    CompileError::Internal("url/open requires 1 argument".to_string())
                })?;
                let url_code = emit_expr(arg0, env, Some(&ValueType::String), true, ctx)?;
                let call = format!("RefinelUrl.open({url_code})");
                Ok(if ctx.auto_await {
                    format!("await {call}")
                } else {
                    call
                })
            }
            "device/uuid" => {
                let call = "RefinelDevice.uuid()".to_string();
                Ok(if ctx.auto_await {
                    format!("await {call}")
                } else {
                    call
                })
            }
            "clock/now-ms" => {
                let call = "RefinelClock.nowMs()".to_string();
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
            let mut body_locals: Vec<&str> = ctx.local_names.to_vec();
            body_locals.push(p.name.as_str());
            let body_ctx = EmitCtx {
                local_names: &body_locals,
                ..pure_ctx
            };
            let body_code = emit_expr_coerced(body, &body_env, expected_ret, &body_ctx)?;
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
            let mut body_locals: Vec<&str> = ctx.local_names.to_vec();
            body_locals.push(p1.name.as_str());
            body_locals.push(p2.name.as_str());
            let body_ctx = EmitCtx {
                local_names: &body_locals,
                ..pure_ctx
            };
            let body_code = emit_expr_coerced(body, &body_env, expected_ret, &body_ctx)?;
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
        "floor" => {
            let a = emit_expr_coerced(&args[0], env, Some(&ValueType::Float), ctx)?;
            Ok(format!("RefinelRuntime.floor({a})"))
        }
        "ceil" => {
            let a = emit_expr_coerced(&args[0], env, Some(&ValueType::Float), ctx)?;
            Ok(format!("RefinelRuntime.ceil({a})"))
        }
        "round" => {
            let a = emit_expr_coerced(&args[0], env, Some(&ValueType::Float), ctx)?;
            Ok(format!("RefinelRuntime.round({a})"))
        }
        "sqrt" => {
            let a = emit_expr_coerced(&args[0], env, Some(&ValueType::Float), ctx)?;
            Ok(format!("RefinelRuntime.sqrt({a})"))
        }
        "pow" => {
            let base = emit_expr_coerced(&args[0], env, Some(&ValueType::Float), ctx)?;
            let exp = emit_expr_coerced(&args[1], env, Some(&ValueType::Float), ctx)?;
            Ok(format!("RefinelRuntime.pow({base}, {exp})"))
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
            let arg_ty = infer_expr_type(ctx.app, ctx.screen, &args[0], env, None);
            let a = emit_expr(&args[0], env, arg_ty.as_ref(), false, ctx)?;
            if arg_ty == Some(ValueType::String) {
                Ok(format!("({a}).unicodeScalars.count"))
            } else {
                Ok(format!("{a}.count"))
            }
        }
        "substring" => {
            let s = emit_expr(&args[0], env, Some(&ValueType::String), true, ctx)?;
            let start = emit_expr(&args[1], env, Some(&ValueType::Int), true, ctx)?;
            let end = emit_expr(&args[2], env, Some(&ValueType::Int), true, ctx)?;
            Ok(format!("RefinelRuntime.substring({s}, {start}, {end})"))
        }
        "index-of" => {
            let s = emit_expr(&args[0], env, Some(&ValueType::String), true, ctx)?;
            let needle = emit_expr(&args[1], env, Some(&ValueType::String), true, ctx)?;
            Ok(format!("RefinelRuntime.indexOf({s}, {needle})"))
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
        "clipboard/copy"
            | "biometrics/authenticate"
            | "http/get"
            | "http/post"
            | "http/post-json"
            | "http/put-json"
            | "http/patch-json"
            | "http/delete"
            | "storage/get"
            | "storage/set"
            | "storage/remove"
            | "url/open"
            | "device/uuid"
            | "clock/now-ms"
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
    swift_icon_expr_with_color(icon_name, size_expr, ".primary")
}

fn swift_icon_expr_with_color(icon_name: &str, size_expr: &str, color_expr: &str) -> String {
    if let Some(sf) = swift_known_sf_symbol(icon_name) {
        return format!(
            "Image(systemName: {}).font(.system(size: {size_expr}))",
            swift_string_literal(sf)
        );
    }
    swift_vector_icon_expr(icon_name, size_expr, color_expr)
}

fn swift_vector_icon_expr(icon_name: &str, size_expr: &str, color_expr: &str) -> String {
    let canonical = refinel_core::canonical_icon_name(icon_name).unwrap_or(icon_name);
    if let Some(entry) = refinel_core::lookup_icon(canonical) {
        let mut shapes_code = String::new();
        for shape in &entry.paths {
            let mut path_cmds = String::new();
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
            let filled = if shape.filled { "true" } else { "false" };
            shapes_code.push_str(&format!(
                "RefinelVectorIconShape(filled: {filled}, draw: {{ p in\n{path_cmds}}}), "
            ));
        }
        return format!(
            "RefinelVectorIcon(name: {}, size: {size_expr}, color: {color_expr}, shapes: [{shapes_code}])",
            swift_string_literal(canonical)
        );
    }
    if let Some(sf) = swift_known_sf_symbol(icon_name) {
        return format!(
            "Image(systemName: {}).font(.system(size: {size_expr}))",
            swift_string_literal(sf)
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
