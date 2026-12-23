#if os(macOS)
import SwiftUI

#if canImport(AppKit)
import AppKit
#elseif canImport(UIKit)
import UIKit
#endif

public enum RefinelInspectorChromeStyle: Sendable, Equatable {
    case popover
    case sidePanel
    case sheet
}

/// Direct-editing inspector panel supporting provenance-aware editing:
/// - Literal properties: 60fps local preview + S-expr writeback on finish/settle
/// - Token properties: 3-way edit (update theme token / detach or switch token / ask AI)
/// - Expression properties: protected display + AI request handoff
public struct RefinelInspectorPanel: View {
    public let client: RefinelDevClient
    public let chromeStyle: RefinelInspectorChromeStyle
    public let onTogglePresentation: (() -> Void)?
    public let onClose: (() -> Void)?
    public let onDragChanged: ((CGSize) -> Void)?
    public let onDragEnded: ((CGSize) -> Void)?

    @Environment(\.colorScheme) private var environmentColorScheme
    @State private var nodeAINote: String = ""

    public init(
        client: RefinelDevClient,
        chromeStyle: RefinelInspectorChromeStyle = .sidePanel,
        onTogglePresentation: (() -> Void)? = nil,
        onClose: (() -> Void)? = nil,
        onDragChanged: ((CGSize) -> Void)? = nil,
        onDragEnded: ((CGSize) -> Void)? = nil
    ) {
        self.client = client
        self.chromeStyle = chromeStyle
        self.onTogglePresentation = onTogglePresentation
        self.onClose = onClose
        self.onDragChanged = onDragChanged
        self.onDragEnded = onDragEnded
    }

    private var activeColorScheme: ColorScheme {
        client.colorSchemeOverride.preferredColorScheme ?? environmentColorScheme
    }

    public var body: some View {
        let content = VStack(spacing: 0) {
            headerBar
            if let snapshot = client.snapshot {
                HStack(spacing: 8) {
                    hierarchyStrip(tree: snapshot.tree)
                    if let node = client.selectedNode {
                        addPropertyMenu(for: node, isRoot: isEffectiveRootNode(snapshot.tree, targetID: node.id))
                            .padding(.trailing, 14)
                    }
                }
                ScrollViewReader { inspectorScrollProxy in
                    ScrollView {
                        VStack(alignment: .leading, spacing: 12) {
                            if let node = client.selectedNode {
                                selectedNodeSection(
                                    node: node,
                                    tokens: snapshot.tokens,
                                    isRoot: isEffectiveRootNode(snapshot.tree, targetID: node.id)
                                )
                            } else {
                                emptySelectionPlaceholder
                            }
                            Color.clear
                                .frame(height: 1)
                                .id("inspector_bottom")
                        }
                        .padding(.horizontal, 14)
                        .padding(.top, 8)
                        .padding(.bottom, 16)
                    }
                    .onChange(of: client.selectedNodeID, initial: true) { _, _ in
                        scrollInspectorIfRequested(proxy: inspectorScrollProxy)
                    }
                    .onChange(of: client.uiTestScrollTarget, initial: true) { _, _ in
                        scrollInspectorIfRequested(proxy: inspectorScrollProxy)
                    }
                }
            } else {
                VStack(spacing: 10) {
                    Image(systemName: "bolt.slash")
                        .font(.system(size: 24))
                        .foregroundStyle(.secondary)
                    Text("未接続")
                        .font(.subheadline.weight(.medium))
                        .foregroundStyle(.secondary)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }

        if chromeStyle == .popover {
            content
                .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                .clipShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
                .shadow(color: Color.black.opacity(0.08), radius: 3, y: 1)
                .shadow(color: Color.black.opacity(0.18), radius: 22, y: 10)
        } else {
            content
                .background(inspectorBackground)
        }
    }

    private var inspectorBackground: Color {
        #if canImport(AppKit)
        activeColorScheme == .dark
            ? Color(nsColor: .controlBackgroundColor)
            : Color(nsColor: .windowBackgroundColor)
        #elseif canImport(UIKit)
        Color(uiColor: .secondarySystemBackground)
        #else
        Color.gray.opacity(0.08)
        #endif
    }

    private var cardBackground: Color {
        #if canImport(AppKit)
        if chromeStyle == .popover {
            return activeColorScheme == .dark
                ? Color(nsColor: .windowBackgroundColor).opacity(0.82)
                : Color.white.opacity(0.88)
        }
        return activeColorScheme == .dark
            ? Color(nsColor: .windowBackgroundColor)
            : Color.white
        #elseif canImport(UIKit)
        Color(uiColor: .systemBackground)
        #else
        Color.white
        #endif
    }

    private var headerBar: some View {
        VStack(spacing: 6) {
            if chromeStyle == .popover {
                Capsule()
                    .fill(Color.primary.opacity(0.18))
                    .frame(width: 34, height: 4)
                    .padding(.top, 7)
                    .frame(maxWidth: .infinity)
                    .contentShape(Rectangle())
                    .gesture(popoverDragGesture)
            }

            HStack(spacing: 8) {
                headerTitleRegion

                if let onTogglePresentation {
                    Button(action: onTogglePresentation) {
                        Image(systemName: chromeStyle == .popover ? "sidebar.right" : "rectangle.on.rectangle")
                            .font(.system(size: 12, weight: .medium))
                            .foregroundStyle(.secondary)
                            .contentTransition(.symbolEffect(.replace))
                            .frame(width: 26, height: 26)
                            .background(Color.primary.opacity(0.06), in: Circle())
                    }
                    .buttonStyle(RefinelSpringButtonStyle(shape: Circle()))
                    .help(chromeStyle == .popover ? "サイドパネルに切り替え" : "ポップオーバーに切り替え")
                }

                Button {
                    if let onClose {
                        onClose()
                    } else {
                        client.selectNode(nil)
                    }
                } label: {
                    Image(systemName: "xmark")
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(.secondary)
                        .frame(width: 26, height: 26)
                        .background(Color.primary.opacity(0.06), in: Circle())
                }
                .buttonStyle(RefinelSpringButtonStyle(shape: Circle()))
                .help("閉じる")
            }
            .padding(.horizontal, 14)
            .padding(.top, chromeStyle == .popover ? 2 : 12)
            .padding(.bottom, 6)
        }
    }

    @ViewBuilder
    private var headerTitleRegion: some View {
        let titleContent = HStack(spacing: 7) {
            if let node = client.selectedNode {
                Image(systemName: iconName(for: node.kind))
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(.secondary)
                    .contentTransition(.symbolEffect(.replace))
                Text(node.id)
                    .font(.system(.subheadline, design: .monospaced).weight(.semibold))
                    .foregroundStyle(.primary)
                    .lineLimit(1)
                    .contentTransition(.opacity)
            } else {
                Text("Inspector")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(.primary)
                    .lineLimit(1)
            }
            Spacer(minLength: 4)
        }
        .animation(RefinelMotion.selectionSnappy, value: client.selectedNodeID)
        .contentShape(Rectangle())

        if chromeStyle == .popover {
            titleContent.gesture(popoverDragGesture)
        } else {
            titleContent
        }
    }

    private var popoverDragGesture: some Gesture {
        DragGesture(coordinateSpace: .named(RefinelCanvasCoordinateSpace.name))
            .onChanged { value in
                onDragChanged?(value.translation)
            }
            .onEnded { value in
                onDragEnded?(value.translation)
            }
    }

    private func hierarchyStrip(tree: RenderNode) -> some View {
        let flat = tree.flattenedNodes()
        let hasTrailingAction = client.selectedNode != nil
        return ScrollViewReader { scrollProxy in
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 6) {
                    ForEach(flat, id: \.node.id) { item in
                        let isSelected = client.selectedNodeID == item.node.id
                        Button {
                            client.selectNode(item.node.id)
                        } label: {
                            HStack(spacing: 5) {
                                Image(systemName: iconName(for: item.node.kind))
                                    .font(.system(size: 10, weight: .medium))
                                Text(item.node.id)
                                    .font(.system(size: 11, weight: isSelected ? .semibold : .medium, design: .monospaced))
                                    .lineLimit(1)
                            }
                            .fixedSize(horizontal: true, vertical: false)
                            .padding(.horizontal, 10)
                            .padding(.vertical, 6)
                            .foregroundStyle(isSelected ? .white : .primary)
                            .background(
                                isSelected ? Color.accentColor : cardBackground,
                                in: RoundedRectangle(cornerRadius: 8, style: .continuous)
                            )
                            .shadow(
                                color: Color.black.opacity(isSelected ? 0.12 : 0.04),
                                radius: isSelected ? 4 : 2,
                                y: 1
                            )
                        }
                        .buttonStyle(
                            RefinelSpringButtonStyle(
                                shape: RoundedRectangle(cornerRadius: 8, style: .continuous),
                                isAccent: isSelected
                            )
                        )
                        .id(item.node.id)
                    }
                }
                .animation(RefinelMotion.selectionSnappy, value: client.selectedNodeID)
                .padding(.leading, 14)
                .padding(.trailing, hasTrailingAction ? 20 : 14)
                .padding(.vertical, 6)
            }
            .mask {
                HStack(spacing: 0) {
                    LinearGradient(
                        colors: [.clear, .black],
                        startPoint: .leading,
                        endPoint: .trailing
                    )
                    .frame(width: 12)

                    Color.black

                    if hasTrailingAction {
                        LinearGradient(
                            colors: [.black, .clear],
                            startPoint: .leading,
                            endPoint: .trailing
                        )
                        .frame(width: 16)
                    } else {
                        LinearGradient(
                            colors: [.black, .clear],
                            startPoint: .leading,
                            endPoint: .trailing
                        )
                        .frame(width: 12)
                    }
                }
            }
            .onChange(of: client.selectedNodeID, initial: true) { previousID, nextID in
                guard let nextID else { return }
                if previousID == nil {
                    Task { @MainActor in
                        scrollProxy.scrollTo(nextID, anchor: .center)
                    }
                } else {
                    withAnimation(RefinelMotion.popoverAnchorSpring) {
                        scrollProxy.scrollTo(nextID, anchor: .center)
                    }
                }
            }
        }
    }

    private func scrollInspectorIfRequested(proxy: ScrollViewProxy) {
        guard client.selectedNode != nil,
              let rawTarget = client.uiTestScrollTarget?.trimmingCharacters(in: .whitespacesAndNewlines),
              !rawTarget.isEmpty else {
            return
        }
        let targetID: String
        switch rawTarget.lowercased() {
        case "bottom":
            targetID = "inspector_bottom"
        case "ai_request", "ai":
            targetID = "ai_request"
        default:
            targetID = "prop:\(rawTarget)"
        }
        Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(120))
            proxy.scrollTo(targetID, anchor: .bottom)
        }
    }

    private var emptySelectionPlaceholder: some View {
        VStack(spacing: 10) {
            Image(systemName: "cursorarrow.click.2")
                .font(.system(size: 26))
                .foregroundStyle(.secondary)
            Text("要素を選択")
                .font(.subheadline.weight(.medium))
                .foregroundStyle(.secondary)
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 44)
    }

    private enum StackAxisOption: String, Hashable, Sendable {
        case vertical = "vstack"
        case horizontal = "hstack"
    }

    @ViewBuilder
    private func selectedNodeSection(node: RenderNode, tokens: TokensSnapshot, isRoot: Bool) -> some View {
        if node.kind == "vstack" || node.kind == "hstack" {
            stackAxisCard(node: node)
                .id("stack_axis")
        }

        let orderedProps = prioritizedProps(for: node, isRoot: isRoot)
        if orderedProps.isEmpty {
            Text("プロパティなし")
                .font(.caption)
                .foregroundStyle(.secondary)
                .padding(14)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(cardBackground, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                .shadow(color: Color.black.opacity(0.03), radius: 1.5, y: 0.5)
                .shadow(color: Color.black.opacity(0.05), radius: 6, y: 2)
        } else {
            VStack(alignment: .leading, spacing: 12) {
                ForEach(orderedProps) { prop in
                    PropertyEditorCard(
                        node: node,
                        prop: prop,
                        tokens: tokens,
                        client: client,
                        activeColorScheme: activeColorScheme,
                        cardBackground: cardBackground
                    )
                    .id("prop:\(prop.name)")
                    .transition(.opacity.combined(with: .scale(scale: 0.97, anchor: .top)))
                }
            }
            .animation(RefinelMotion.popoverPresentationSpring, value: orderedProps.map(\.name))
        }

        nodeAIRequestCard(node: node)
            .id("ai_request")
    }

    private func stackAxisCard(node: RenderNode) -> some View {
        let currentAxis: StackAxisOption = node.kind == "hstack" ? .horizontal : .vertical
        return VStack(alignment: .leading, spacing: 10) {
            Text("並び方向")
                .font(.subheadline.weight(.semibold))

            RefinelSegmentedControl(
                options: [
                    RefinelSegmentedOption(value: StackAxisOption.vertical, title: "縦並び"),
                    RefinelSegmentedOption(value: StackAxisOption.horizontal, title: "横並び")
                ],
                selection: currentAxis,
                style: .rounded(cornerRadius: 9),
                fontSize: 12,
                horizontalPadding: 8,
                verticalPadding: 6,
                expandsEqually: true
            ) { nextAxis in
                guard nextAxis != currentAxis else { return }
                client.toggleStackAxis(nodeID: node.editableNodeId)
            }
        }
        .padding(12)
        .background(cardBackground, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
        .shadow(color: Color.black.opacity(0.03), radius: 1.5, y: 0.5)
        .shadow(color: Color.black.opacity(0.05), radius: 6, y: 2)
    }

    private func isEffectiveRootNode(_ tree: RenderNode, targetID: String) -> Bool {
        if tree.id == targetID {
            return true
        }
        if tree.kind == "if", let active = tree.children.first {
            return isEffectiveRootNode(active, targetID: targetID)
        }
        return false
    }

    private func prioritizedProps(for node: RenderNode, isRoot: Bool) -> [ResolvedProp] {
        let visibleProps = isRoot
            ? node.props.filter { $0.name != "width" && $0.name != "height" }
            : node.props
        guard ["text-field", "text", "button"].contains(node.kind) else {
            return visibleProps
        }
        let priorityOrder = ["font", "weight", "size", "color"]
        var prioritized: [ResolvedProp] = []
        var remainder: [ResolvedProp] = []
        for name in priorityOrder {
            if let prop = visibleProps.first(where: { $0.name == name }) {
                prioritized.append(prop)
            }
        }
        let prioritySet = Set(priorityOrder)
        for prop in visibleProps where !prioritySet.contains(prop.name) {
            remainder.append(prop)
        }
        return prioritized + remainder
    }

    private func addPropertyMenu(for node: RenderNode, isRoot: Bool) -> some View {
        let existing = Set(node.props.map(\.name))
        let candidates = AddablePropertySpec.available(for: node.kind).filter { spec in
            !existing.contains(spec.name) && !(isRoot && (spec.name == "width" || spec.name == "height"))
        }

        return Menu {
            if candidates.isEmpty {
                Text("追加可能なプロパティなし")
            } else {
                ForEach(candidates) { spec in
                    Button {
                        client.commitEdit(ops: [spec.makeRewriteOp(nodeId: node.editableNodeId)])
                    } label: {
                        Label(spec.label, systemImage: spec.symbol)
                    }
                }
            }
        } label: {
            HStack(spacing: 4) {
                Image(systemName: "plus")
                    .font(.system(size: 10, weight: .bold))
                Text("追加")
                    .font(.caption.weight(.semibold))
            }
            .foregroundStyle(.primary)
            .padding(.horizontal, 10)
            .padding(.vertical, 6)
            .background(Color.primary.opacity(0.08), in: Capsule())
            .refinelHoverSurface(in: Capsule())
        }
        #if os(macOS)
        .menuStyle(.button)
        .buttonStyle(.plain)
        .menuIndicator(.hidden)
        #endif
        .fixedSize()
    }

    private func nodeAIRequestCard(node: RenderNode) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            Label("AIに依頼", systemImage: "sparkles")
                .font(.caption.weight(.semibold))
                .foregroundStyle(.secondary)

            HStack(spacing: 8) {
                TextField("変更内容を入力", text: $nodeAINote)
                    .textFieldStyle(.plain)
                    .font(.caption)
                    .padding(.horizontal, 10)
                    .padding(.vertical, 7)
                    .background(Color.primary.opacity(0.06), in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                    .onSubmit {
                        submitNodeAIRequest(nodeID: node.id)
                    }

                let isEmpty = nodeAINote.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                Button {
                    submitNodeAIRequest(nodeID: node.id)
                } label: {
                    Text("送信")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(isEmpty ? Color.secondary : Color.white)
                        .padding(.horizontal, 12)
                        .padding(.vertical, 7)
                        .background(
                            isEmpty ? Color.primary.opacity(0.06) : Color.accentColor,
                            in: RoundedRectangle(cornerRadius: 8, style: .continuous)
                        )
                }
                .buttonStyle(
                    RefinelSpringButtonStyle(
                        shape: RoundedRectangle(cornerRadius: 8, style: .continuous),
                        isAccent: !isEmpty
                    )
                )
                .disabled(isEmpty)
                .animation(RefinelMotion.hoverTransition, value: isEmpty)
            }
        }
        .padding(12)
        .background(cardBackground, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
        .shadow(color: Color.black.opacity(0.03), radius: 1.5, y: 0.5)
        .shadow(color: Color.black.opacity(0.05), radius: 6, y: 2)
    }

    private func submitNodeAIRequest(nodeID: String) {
        let trimmed = nodeAINote.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        client.sendAIRequest(nodeID: nodeID, property: nil, note: trimmed)
        nodeAINote = ""
    }

    private func iconName(for kind: String) -> String {
        switch kind {
        case "vstack": return "rectangle.split.1x2"
        case "hstack": return "rectangle.split.2x1"
        case "box": return "square"
        case "text": return "textformat"
        case "button": return "hand.tap"
        case "text-field": return "character.cursor.ibeam"
        case "if": return "arrow.triangle.branch"
        case "for": return "list.bullet"
        default: return "cube"
        }
    }
}

// MARK: - Addable Property Specs

private enum AddablePropertyDefault {
    case literal(LiteralValue)
    case icon(String)
}

private struct AddablePropertySpec: Identifiable {
    let name: String
    let label: String
    let symbol: String
    let defaultOp: AddablePropertyDefault

    var id: String { name }

    init(name: String, label: String, symbol: String, defaultValue: LiteralValue) {
        self.name = name
        self.label = label
        self.symbol = symbol
        self.defaultOp = .literal(defaultValue)
    }

    init(name: String, label: String, symbol: String, defaultIconRef: String) {
        self.name = name
        self.label = label
        self.symbol = symbol
        self.defaultOp = .icon(defaultIconRef)
    }

    func makeRewriteOp(nodeId: String) -> RewriteOp {
        switch defaultOp {
        case .literal(let value):
            return .setNodePropLiteral(nodeId: nodeId, prop: name, value: value)
        case .icon(let iconRef):
            return .setNodePropIcon(nodeId: nodeId, prop: name, iconRef: iconRef)
        }
    }

    static func available(for kind: String) -> [AddablePropertySpec] {
        switch kind {
        case "text-field":
            return [
                AddablePropertySpec(name: "font", label: "フォント", symbol: "textformat.abc", defaultValue: .keyword("rounded")),
                AddablePropertySpec(name: "weight", label: "ウェイト", symbol: "bold", defaultValue: .keyword("medium")),
                AddablePropertySpec(name: "size", label: "サイズ", symbol: "textformat.size", defaultValue: .int(16)),
                AddablePropertySpec(name: "color", label: "文字色", symbol: "paintpalette", defaultValue: .str("#0F172A")),
                AddablePropertySpec(name: "placeholder", label: "プレースホルダ", symbol: "text.cursor", defaultValue: .str("Type here")),
                AddablePropertySpec(name: "align", label: "テキスト揃え", symbol: "text.alignleft", defaultValue: .keyword("leading")),
                AddablePropertySpec(name: "bg", label: "背景色", symbol: "paintbrush", defaultValue: .str("#FFFFFF")),
                AddablePropertySpec(name: "border-color", label: "外枠の色", symbol: "square", defaultValue: .str("#2563EB")),
                AddablePropertySpec(name: "border", label: "外枠", symbol: "square", defaultValue: .int(1)),
                AddablePropertySpec(name: "padding", label: "パディング", symbol: "arrow.up.left.and.arrow.down.right", defaultValue: .int(12)),
                AddablePropertySpec(name: "radius", label: "角丸", symbol: "app", defaultValue: .int(12)),
                AddablePropertySpec(name: "shadow", label: "影の濃さ", symbol: "square.on.square", defaultValue: .int(30)),
                AddablePropertySpec(name: "width", label: "幅", symbol: "arrow.left.and.right", defaultValue: .int(240)),
                AddablePropertySpec(name: "height", label: "高さ", symbol: "arrow.up.and.down", defaultValue: .int(44))
            ]
        case "text":
            return [
                AddablePropertySpec(name: "font", label: "フォント", symbol: "textformat.abc", defaultValue: .keyword("rounded")),
                AddablePropertySpec(name: "weight", label: "ウェイト", symbol: "bold", defaultValue: .keyword("semibold")),
                AddablePropertySpec(name: "size", label: "サイズ", symbol: "textformat.size", defaultValue: .int(16)),
                AddablePropertySpec(name: "color", label: "文字色", symbol: "paintpalette", defaultValue: .str("#2563EB")),
                AddablePropertySpec(name: "icon", label: "アイコン", symbol: "sparkles", defaultIconRef: ":icon/sparkles"),
                AddablePropertySpec(name: "align", label: "テキスト揃え", symbol: "text.alignleft", defaultValue: .keyword("leading")),
                AddablePropertySpec(name: "wrap", label: "折り返し", symbol: "text.justify", defaultValue: .keyword("wrap")),
                AddablePropertySpec(name: "bg", label: "背景色", symbol: "paintbrush", defaultValue: .str("#E2E8F0")),
                AddablePropertySpec(name: "border-color", label: "外枠の色", symbol: "square", defaultValue: .str("#2563EB")),
                AddablePropertySpec(name: "border", label: "外枠", symbol: "square", defaultValue: .int(1)),
                AddablePropertySpec(name: "padding", label: "パディング", symbol: "arrow.up.left.and.arrow.down.right", defaultValue: .int(8)),
                AddablePropertySpec(name: "radius", label: "角丸", symbol: "app", defaultValue: .int(8)),
                AddablePropertySpec(name: "shadow", label: "影の濃さ", symbol: "square.on.square", defaultValue: .int(30)),
                AddablePropertySpec(name: "width", label: "幅", symbol: "arrow.left.and.right", defaultValue: .int(160)),
                AddablePropertySpec(name: "height", label: "高さ", symbol: "arrow.up.and.down", defaultValue: .int(40))
            ]
        case "button":
            return [
                AddablePropertySpec(name: "font", label: "フォント", symbol: "textformat.abc", defaultValue: .keyword("rounded")),
                AddablePropertySpec(name: "weight", label: "ウェイト", symbol: "bold", defaultValue: .keyword("semibold")),
                AddablePropertySpec(name: "size", label: "サイズ", symbol: "textformat.size", defaultValue: .int(16)),
                AddablePropertySpec(name: "color", label: "文字色", symbol: "paintpalette", defaultValue: .str("#FFFFFF")),
                AddablePropertySpec(name: "icon", label: "アイコン", symbol: "doc.on.doc", defaultIconRef: ":icon/copy"),
                AddablePropertySpec(name: "bg", label: "背景色", symbol: "paintbrush", defaultValue: .str("#2563EB")),
                AddablePropertySpec(name: "border-color", label: "外枠の色", symbol: "square", defaultValue: .str("#0F172A")),
                AddablePropertySpec(name: "border", label: "外枠", symbol: "square", defaultValue: .int(1)),
                AddablePropertySpec(name: "padding", label: "パディング", symbol: "arrow.up.left.and.arrow.down.right", defaultValue: .int(12)),
                AddablePropertySpec(name: "radius", label: "角丸", symbol: "app", defaultValue: .int(12)),
                AddablePropertySpec(name: "shadow", label: "影の濃さ", symbol: "square.on.square", defaultValue: .int(30)),
                AddablePropertySpec(name: "width", label: "幅", symbol: "arrow.left.and.right", defaultValue: .int(120)),
                AddablePropertySpec(name: "height", label: "高さ", symbol: "arrow.up.and.down", defaultValue: .int(44))
            ]
        case "vstack", "hstack":
            return [
                AddablePropertySpec(name: "gap", label: "要素間隔", symbol: "distribute.vertical.center", defaultValue: .int(12)),
                AddablePropertySpec(name: "padding", label: "パディング", symbol: "arrow.up.left.and.arrow.down.right", defaultValue: .int(16)),
                AddablePropertySpec(name: "align", label: "整列", symbol: "align.horizontal.center", defaultValue: .keyword("leading")),
                AddablePropertySpec(name: "bg", label: "背景色", symbol: "paintbrush", defaultValue: .str("#F1F5F9")),
                AddablePropertySpec(name: "border-color", label: "外枠の色", symbol: "square", defaultValue: .str("#2563EB")),
                AddablePropertySpec(name: "border", label: "外枠", symbol: "square", defaultValue: .int(1)),
                AddablePropertySpec(name: "radius", label: "角丸", symbol: "app", defaultValue: .int(12)),
                AddablePropertySpec(name: "shadow", label: "影の濃さ", symbol: "square.on.square", defaultValue: .int(30)),
                AddablePropertySpec(name: "width", label: "幅", symbol: "arrow.left.and.right", defaultValue: .int(240)),
                AddablePropertySpec(name: "height", label: "高さ", symbol: "arrow.up.and.down", defaultValue: .int(120))
            ]
        case "box":
            return [
                AddablePropertySpec(name: "padding", label: "パディング", symbol: "arrow.up.left.and.arrow.down.right", defaultValue: .int(12)),
                AddablePropertySpec(name: "align", label: "整列", symbol: "align.horizontal.center", defaultValue: .keyword("leading")),
                AddablePropertySpec(name: "bg", label: "背景色", symbol: "paintbrush", defaultValue: .str("#F1F5F9")),
                AddablePropertySpec(name: "border-color", label: "外枠の色", symbol: "square", defaultValue: .str("#2563EB")),
                AddablePropertySpec(name: "border", label: "外枠", symbol: "square", defaultValue: .int(1)),
                AddablePropertySpec(name: "radius", label: "角丸", symbol: "app", defaultValue: .int(12)),
                AddablePropertySpec(name: "shadow", label: "影の濃さ", symbol: "square.on.square", defaultValue: .int(30)),
                AddablePropertySpec(name: "width", label: "幅", symbol: "arrow.left.and.right", defaultValue: .int(120)),
                AddablePropertySpec(name: "height", label: "高さ", symbol: "arrow.up.and.down", defaultValue: .int(48))
            ]
        default:
            return []
        }
    }
}

// MARK: - Property Editor Card

private enum TokenEditMode: String, CaseIterable, Identifiable, Hashable, Sendable {
    case editToken
    case detachNode
    case askAI

    var id: String { rawValue }

    func label(isColor: Bool) -> String {
        switch self {
        case .editToken:
            return isColor ? "テーマ色を変更" : "トークンを変更"
        case .detachNode:
            return "この要素だけ変更"
        case .askAI:
            return "AIに任せる"
        }
    }
}

private struct PropertyEditorCard: View {
    let node: RenderNode
    let prop: ResolvedProp
    let tokens: TokensSnapshot
    let client: RefinelDevClient
    let activeColorScheme: ColorScheme
    let cardBackground: Color

    @State private var tokenEditMode: TokenEditMode = .editToken
    @State private var aiNote: String = ""
    @State private var textDraft: String = ""
    @State private var isEditingTextDraft: Bool = false

    private var targetNodeID: String {
        node.editableNodeId
    }

    private var effectiveValue: ResolvedPropValue {
        client.effectiveValue(for: node.id, prop: prop)
    }

    private var canRemoveProperty: Bool {
        if prop.name == "on-tap" || prop.name == "on-submit" { return false }
        if node.kind == "text" && prop.name == "value" { return false }
        if node.kind == "button" && prop.name == "label" { return false }
        if node.kind == "text-field" && prop.name == "bind" { return false }
        return true
    }

    private var displayTitle: String {
        switch prop.name {
        case "font": return "フォント"
        case "weight": return "ウェイト"
        case "size": return "サイズ"
        case "color": return "文字色"
        case "bg": return "背景色"
        case "border": return "外枠"
        case "border-color": return "外枠の色"
        case "padding": return "パディング"
        case "margin": return "マージン"
        case "gap": return "要素間隔"
        case "radius": return "角丸"
        case "shadow": return "影の濃さ"
        case "width": return "幅"
        case "height": return "高さ"
        case "align": return "整列"
        case "wrap": return "折り返し"
        case "placeholder": return "プレースホルダ"
        case "bind": return "バインド"
        case "label": return "ラベル"
        case "value": return "テキスト"
        case "icon": return "アイコン"
        case "on-tap": return "アクション"
        case "on-submit": return "送信時の動作"
        default: return prop.name
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 8) {
                Text(displayTitle)
                    .font(.subheadline.weight(.semibold))

                provenancePill

                Spacer()

                if canRemoveProperty {
                    Button {
                        client.commitEdit(ops: [.removeNodeProp(nodeId: targetNodeID, prop: prop.name)])
                    } label: {
                        Image(systemName: "trash")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .padding(5)
                            .background(Color.primary.opacity(0.05), in: Circle())
                    }
                    .buttonStyle(RefinelSpringButtonStyle(shape: Circle()))
                    .help("プロパティを削除")
                }
            }

            editorBody
        }
        .padding(12)
        .background(cardBackground, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
        .shadow(color: Color.black.opacity(0.03), radius: 1.5, y: 0.5)
        .shadow(
            color: Color.black.opacity(client.selectedProperty == prop.name ? 0.12 : 0.05),
            radius: client.selectedProperty == prop.name ? 9 : 6,
            y: 2
        )
    }

    @ViewBuilder
    private var provenancePill: some View {
        switch prop.provenance {
        case .literal:
            HStack(spacing: 5) {
                Circle()
                    .fill(Color.green)
                    .frame(width: 6, height: 6)
                Text("直接値")
                    .font(.caption2.weight(.medium))
                    .foregroundStyle(.secondary)
            }
            .padding(.horizontal, 7)
            .padding(.vertical, 3)
            .background(Color.primary.opacity(0.05), in: Capsule())

        case .token(let tokenRef, let category, let tokenName):
            HStack(spacing: 6) {
                HStack(spacing: 5) {
                    Circle()
                        .fill(Color.accentColor)
                        .frame(width: 6, height: 6)
                    Text(tokenName)
                        .font(.caption2.monospaced().weight(.medium))
                        .foregroundStyle(.secondary)
                }
                .padding(.horizontal, 7)
                .padding(.vertical, 3)
                .background(Color.primary.opacity(0.05), in: Capsule())

                if category != "color",
                   let usageCount = tokens.usageCount(forTokenRef: tokenRef, category: category, tokenName: tokenName),
                   usageCount > 0 {
                    Text("\(usageCount)箇所")
                        .font(.caption2.monospacedDigit().weight(.medium))
                        .foregroundStyle(.secondary)
                        .padding(.horizontal, 7)
                        .padding(.vertical, 3)
                        .background(Color.primary.opacity(0.05), in: Capsule())
                }
            }

        case .expression:
            HStack(spacing: 4) {
                Circle()
                    .fill(Color.orange)
                    .frame(width: 6, height: 6)
                Text("式")
                    .font(.caption2.weight(.medium))
                    .foregroundStyle(.secondary)
            }
            .padding(.horizontal, 7)
            .padding(.vertical, 3)
            .background(Color.primary.opacity(0.05), in: Capsule())
        }
    }

    @ViewBuilder
    private var editorBody: some View {
        switch prop.provenance {
        case .literal:
            literalEditor
        case .token(let tokenRef, let category, let tokenName):
            tokenEditor(tokenRef: tokenRef, category: category, tokenName: tokenName)
        case .expression(let source):
            expressionEditor(source: source)
        }
    }

    // MARK: - Literal Editor

    @ViewBuilder
    private var literalEditor: some View {
        if prop.name == "font" {
            FontPropertyEditor(
                nodeID: targetNodeID,
                propName: prop.name,
                effectiveValue: effectiveValue,
                client: client
            )
        } else if prop.name == "weight" {
            WeightPropertyEditor(
                nodeID: targetNodeID,
                propName: prop.name,
                effectiveValue: effectiveValue,
                client: client
            )
        } else if isColorProperty(prop.name) {
            literalColorEditor
        } else if isNumericProperty(prop.name) {
            NumericPropertyEditor(
                nodeID: targetNodeID,
                prop: prop,
                effectiveValue: effectiveValue,
                range: numericRange(for: effectiveValue, propName: prop.name),
                tokens: tokens,
                suggestedTokenCategory: suggestedTokenCategory(for: prop.name),
                client: client
            )
        } else if prop.name == "align" {
            if ["vstack", "hstack", "zstack", "box"].contains(node.kind) {
                alignAxisEditor
            } else {
                keywordPillEditor(options: alignOptions(for: node.kind))
            }
        } else if prop.name == "wrap" {
            wrapEditor
        } else if prop.name == "icon" {
            iconPickerEditor(current: extractIconName(from: effectiveValue))
        } else {
            switch effectiveValue {
            case .string(let s):
                literalStringEditor(current: s)
            case .number, .percent:
                NumericPropertyEditor(
                    nodeID: targetNodeID,
                    prop: prop,
                    effectiveValue: effectiveValue,
                    range: numericRange(for: effectiveValue, propName: prop.name),
                    tokens: tokens,
                    suggestedTokenCategory: suggestedTokenCategory(for: prop.name),
                    client: client
                )
            case .bool(let b):
                Toggle("有効", isOn: Binding(
                    get: { b },
                    set: { newVal in
                        client.setLiveNodePropOverride(nodeID: targetNodeID, prop: prop.name, value: .bool(value: newVal))
                        client.commitEdit(ops: [.setNodePropLiteral(nodeId: targetNodeID, prop: prop.name, value: .bool(newVal))])
                    }
                ))
                .font(.caption)
            case .color:
                literalColorEditor
            case .keyword(let kw):
                keywordPillEditor(options: [RefinelTypography.normalizeKeyword(kw) ?? kw])
            case .action(let name, _):
                HStack(spacing: 6) {
                    Image(systemName: "bolt.fill")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                    Text(name)
                        .font(.caption.monospaced())
                        .foregroundStyle(.primary)
                }
            case .stateBind(let stateName, _):
                Text(stateName)
                    .font(.caption.monospaced())
                    .foregroundStyle(.primary)
            case .icon(let name):
                iconPickerEditor(current: RefinelIcons.normalize(name))
            case .asset(let name, _):
                Text(name)
                    .font(.caption.monospaced())
                    .foregroundStyle(.primary)
            case .stringList(let values):
                Text(values.joined(separator: ", "))
                    .font(.caption)
                    .foregroundStyle(.primary)
            }
        }
    }

    private func iconPickerEditor(current: String?) -> some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 6) {
                ForEach(RefinelIcons.knownNames, id: \.self) { iconName in
                    let isSelected = current == iconName
                    Button {
                        client.setLiveNodePropOverride(
                            nodeID: targetNodeID,
                            prop: prop.name,
                            value: .icon(name: iconName),
                            broadcast: true
                        )
                        client.commitEdit(ops: [
                            .setNodePropIcon(nodeId: targetNodeID, prop: prop.name, iconRef: ":icon/\(iconName)")
                        ])
                    } label: {
                        HStack(spacing: 5) {
                            Image(systemName: RefinelIcons.sfSymbolName(for: iconName))
                                .font(.system(size: 11, weight: .semibold))
                            Text(iconName)
                                .font(.caption2.monospaced().weight(isSelected ? .semibold : .medium))
                        }
                        .foregroundStyle(isSelected ? .white : .primary)
                        .padding(.horizontal, 9)
                        .padding(.vertical, 6)
                        .background(
                            isSelected ? Color.accentColor : Color.primary.opacity(0.06),
                            in: Capsule()
                        )
                    }
                    .buttonStyle(RefinelSpringButtonStyle(shape: Capsule(), isAccent: isSelected))
                }
            }
            .animation(RefinelMotion.selectionSnappy, value: current)
        }
    }

    private var literalColorEditor: some View {
        let currentHex = extractHex(from: effectiveValue, colorScheme: activeColorScheme) ?? "#2563EB"
        let binding = Binding<Color>(
            get: { Color(refinelHex: currentHex) ?? .accentColor },
            set: { newColor in
                let hex = newColor.toHexString()
                guard hex.caseInsensitiveCompare(currentHex) != .orderedSame else { return }
                client.setDragLock(true)
                client.setLiveNodePropOverride(
                    nodeID: targetNodeID,
                    prop: prop.name,
                    value: .color(light: hex, dark: hex),
                    broadcast: true
                )
                client.scheduleDebouncedCommit(
                    key: "node:\(targetNodeID):\(prop.name)",
                    delayMilliseconds: 350,
                    releaseDragLockAfterCommit: true,
                    ops: [.setNodePropLiteral(nodeId: targetNodeID, prop: prop.name, value: .str(hex))]
                )
            }
        )

        return VStack(alignment: .leading, spacing: 10) {
            if !tokens.colors.isEmpty {
                tokenPickerRow(category: .color, activeTokenName: nil)
            }

            HStack(spacing: 8) {
                Text("カスタム")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                Spacer()
                Text(currentHex)
                    .font(.caption.monospaced())
                    .foregroundStyle(.secondary)
                ColorPicker("", selection: binding, supportsOpacity: true)
                    .labelsHidden()
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 6)
            .background(Color.primary.opacity(0.05), in: RoundedRectangle(cornerRadius: 8, style: .continuous))
        }
    }

    private func literalStringEditor(current: String) -> some View {
        let debounceKey = "str:\(targetNodeID):\(prop.name)"
        let binding = Binding<String>(
            get: { isEditingTextDraft ? textDraft : current },
            set: { newValue in
                isEditingTextDraft = true
                textDraft = newValue
                client.setLiveNodePropOverride(
                    nodeID: targetNodeID,
                    prop: prop.name,
                    value: .string(value: newValue),
                    broadcast: true
                )
                client.scheduleDebouncedCommit(
                    key: debounceKey,
                    delayMilliseconds: 350,
                    ops: [
                        .setNodePropLiteral(nodeId: targetNodeID, prop: prop.name, value: .str(newValue))
                    ]
                )
            }
        )

        return TextField("テキスト", text: binding)
            .textFieldStyle(.plain)
            .font(.caption)
            .padding(.horizontal, 10)
            .padding(.vertical, 7)
            .background(Color.primary.opacity(0.06), in: RoundedRectangle(cornerRadius: 8, style: .continuous))
            .onSubmit {
                commitStringDraft(fallback: current)
            }
            .onDisappear {
                if isEditingTextDraft {
                    commitStringDraft(fallback: current)
                }
            }
    }

    private func commitStringDraft(fallback: String) {
        let debounceKey = "str:\(targetNodeID):\(prop.name)"
        client.cancelDebouncedCommit(key: debounceKey)
        let finalText = isEditingTextDraft ? textDraft : fallback
        isEditingTextDraft = false
        guard finalText != fallback else { return }
        client.commitEdit(ops: [
            .setNodePropLiteral(nodeId: targetNodeID, prop: prop.name, value: .str(finalText))
        ])
    }

    private var currentAlignParts: (horizontal: String, vertical: String) {
        let keyword: String
        if case .keyword(let raw) = effectiveValue {
            keyword = RefinelTypography.normalizeKeyword(raw) ?? raw
        } else {
            keyword = "leading"
        }
        return alignParts(from: keyword)
    }

    private func alignParts(from keyword: String) -> (horizontal: String, vertical: String) {
        switch keyword.lowercased() {
        case "leading", "left": return ("leading", "center")
        case "trailing", "right": return ("trailing", "center")
        case "top": return ("center", "top")
        case "bottom": return ("center", "bottom")
        case "top-leading", "left-top": return ("leading", "top")
        case "top-trailing", "right-top": return ("trailing", "top")
        case "bottom-leading", "left-bottom": return ("leading", "bottom")
        case "bottom-trailing", "right-bottom": return ("trailing", "bottom")
        case "center": return ("center", "center")
        default: return ("leading", "center")
        }
    }

    private func alignKeyword(horizontal: String, vertical: String) -> String {
        switch (horizontal, vertical) {
        case ("leading", "center"): return "leading"
        case ("trailing", "center"): return "trailing"
        case ("center", "top"): return "top"
        case ("center", "bottom"): return "bottom"
        case ("leading", "top"): return "top-leading"
        case ("trailing", "top"): return "top-trailing"
        case ("leading", "bottom"): return "bottom-leading"
        case ("trailing", "bottom"): return "bottom-trailing"
        default: return "center"
        }
    }

    private func commitAlign(horizontal: String? = nil, vertical: String? = nil) {
        let parts = currentAlignParts
        let keyword = alignKeyword(
            horizontal: horizontal ?? parts.horizontal,
            vertical: vertical ?? parts.vertical
        )
        client.setLiveNodePropOverride(
            nodeID: targetNodeID,
            prop: prop.name,
            value: .keyword(value: keyword)
        )
        client.commitEdit(ops: [
            .setNodePropLiteral(nodeId: targetNodeID, prop: prop.name, value: .keyword(keyword))
        ])
    }

    private var alignAxisEditor: some View {
        let parts = currentAlignParts
        let horizontalOptions = [
            RefinelSegmentedOption(value: "leading", title: "左揃え"),
            RefinelSegmentedOption(value: "center", title: "中央"),
            RefinelSegmentedOption(value: "trailing", title: "右揃え")
        ]
        let verticalOptions = [
            RefinelSegmentedOption(value: "top", title: "上揃え"),
            RefinelSegmentedOption(value: "center", title: "中央"),
            RefinelSegmentedOption(value: "bottom", title: "下揃え")
        ]
        return VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                Text("左右")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .frame(width: 24, alignment: .leading)
                RefinelSegmentedControl(
                    options: horizontalOptions,
                    selection: parts.horizontal,
                    style: .rounded(cornerRadius: 9),
                    fontSize: 11.5,
                    horizontalPadding: 8,
                    verticalPadding: 6,
                    minimumScaleFactor: 0.8,
                    expandsEqually: true
                ) { value in
                    commitAlign(horizontal: value)
                }
            }
            HStack(spacing: 8) {
                Text("上下")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .frame(width: 24, alignment: .leading)
                RefinelSegmentedControl(
                    options: verticalOptions,
                    selection: parts.vertical,
                    style: .rounded(cornerRadius: 9),
                    fontSize: 11.5,
                    horizontalPadding: 8,
                    verticalPadding: 6,
                    minimumScaleFactor: 0.9,
                    expandsEqually: true
                ) { value in
                    commitAlign(vertical: value)
                }
            }
        }
    }

    @ViewBuilder
    private func keywordPillEditor(options: [String]) -> some View {
        let currentKeyword: String = {
            if case .keyword(let k) = effectiveValue {
                return RefinelTypography.normalizeKeyword(k) ?? k
            }
            return options.first ?? "center"
        }()

        if options.count <= 4 {
            let matchedSelection = options.first { $0.lowercased() == currentKeyword.lowercased() }
            RefinelSegmentedControl(
                options: options.map { RefinelSegmentedOption(value: $0, title: $0) },
                selection: matchedSelection,
                style: .rounded(cornerRadius: 9),
                fontSize: 12,
                horizontalPadding: 8,
                verticalPadding: 6,
                minimumScaleFactor: 0.8,
                expandsEqually: true
            ) { option in
                client.setLiveNodePropOverride(
                    nodeID: targetNodeID,
                    prop: prop.name,
                    value: .keyword(value: option)
                )
                client.commitEdit(ops: [
                    .setNodePropLiteral(nodeId: targetNodeID, prop: prop.name, value: .keyword(option))
                ])
            }
        } else {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 6) {
                    ForEach(options, id: \.self) { option in
                        let isSelected = option.lowercased() == currentKeyword.lowercased()
                        Button {
                            client.setLiveNodePropOverride(
                                nodeID: targetNodeID,
                                prop: prop.name,
                                value: .keyword(value: option)
                            )
                            client.commitEdit(ops: [
                                .setNodePropLiteral(nodeId: targetNodeID, prop: prop.name, value: .keyword(option))
                            ])
                        } label: {
                            Text(option)
                                .font(.caption.weight(isSelected ? .semibold : .medium))
                                .foregroundStyle(isSelected ? .white : .primary)
                                .padding(.horizontal, 10)
                                .padding(.vertical, 6)
                                .background(
                                    isSelected ? Color.accentColor : Color.primary.opacity(0.06),
                                    in: RoundedRectangle(cornerRadius: 8, style: .continuous)
                                )
                        }
                        .buttonStyle(
                            RefinelSpringButtonStyle(
                                shape: RoundedRectangle(cornerRadius: 8, style: .continuous),
                                isAccent: isSelected
                            )
                        )
                    }
                }
                .animation(RefinelMotion.selectionSnappy, value: currentKeyword)
            }
        }
    }

    private var wrapEditor: some View {
        let options: [RefinelSegmentedOption<RefinelTextWrap>] = [
            RefinelSegmentedOption(value: .wrap, title: "折り返す"),
            RefinelSegmentedOption(value: .nowrap, title: "折り返さない"),
            RefinelSegmentedOption(value: .ellipsis, title: "省略")
        ]
        return RefinelSegmentedControl(
            options: options,
            selection: RefinelTextWrap.resolve(effectiveValue),
            style: .rounded(cornerRadius: 9),
            fontSize: 11.5,
            horizontalPadding: 5,
            verticalPadding: 6,
            minimumScaleFactor: 0.72,
            expandsEqually: true
        ) { option in
            client.setLiveNodePropOverride(
                nodeID: targetNodeID,
                prop: prop.name,
                value: .keyword(value: option.rawValue)
            )
            client.commitEdit(ops: [
                .setNodePropLiteral(
                    nodeId: targetNodeID,
                    prop: prop.name,
                    value: .keyword(option.rawValue)
                )
            ])
        }
    }

    // MARK: - Token Editor (3-way)

    @ViewBuilder
    private func tokenEditor(tokenRef: String, category: String, tokenName: String) -> some View {
        let isColor = category == "color"
        RefinelSegmentedControl(
            options: TokenEditMode.allCases.map { mode in
                RefinelSegmentedOption(value: mode, title: mode.label(isColor: isColor))
            },
            selection: tokenEditMode,
            style: .rounded(cornerRadius: 9),
            fontSize: 11,
            horizontalPadding: 5,
            verticalPadding: 6,
            minimumScaleFactor: 0.72,
            expandsEqually: true
        ) { mode in
            tokenEditMode = mode
        }

        Group {
            switch tokenEditMode {
            case .editToken:
                editTokenDefinitionSection(tokenRef: tokenRef, category: category, tokenName: tokenName)
                    .transition(.opacity.combined(with: .scale(scale: 0.985, anchor: .top)))
            case .detachNode:
                detachOrSwitchTokenSection(category: category, currentTokenName: tokenName)
                    .transition(.opacity.combined(with: .scale(scale: 0.985, anchor: .top)))
            case .askAI:
                aiRequestSection(placeholder: "変更内容を入力")
                    .transition(.opacity.combined(with: .scale(scale: 0.985, anchor: .top)))
            }
        }
        .animation(RefinelMotion.segmentedSpring, value: tokenEditMode)
    }

    @ViewBuilder
    private func editTokenDefinitionSection(tokenRef: String, category: String, tokenName: String) -> some View {
        if category == "color" {
            let pair = client.effectiveColorToken(named: tokenName) ?? RefinelColorPair(light: "#2563EB", dark: "#60A5FA")
            let isDark = activeColorScheme == .dark
            let activeHex = isDark ? pair.dark : pair.light
            let usageCount = tokens.usageCount(forTokenRef: tokenRef, category: category, tokenName: tokenName)

            let colorBinding = Binding<Color>(
                get: { Color(refinelHex: activeHex) ?? .accentColor },
                set: { newColor in
                    let hex = newColor.toHexString()
                    guard hex.caseInsensitiveCompare(activeHex) != .orderedSame else { return }
                    let nextLight = isDark ? pair.light : hex
                    let nextDark = isDark ? hex : pair.dark
                    client.setDragLock(true)
                    client.setLiveColorTokenOverride(
                        name: tokenName,
                        light: nextLight,
                        dark: nextDark,
                        broadcast: true
                    )
                    client.scheduleDebouncedCommit(
                        key: "token:color:\(tokenName):\(isDark ? "dark" : "light")",
                        delayMilliseconds: 350,
                        releaseDragLockAfterCommit: true,
                        ops: [
                            .updateColorToken(
                                name: tokenName,
                                light: isDark ? nil : hex,
                                dark: isDark ? hex : nil
                            )
                        ]
                    )
                }
            )

            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 6) {
                    Text(isDark ? "Dark" : "Light")
                        .font(.caption2.weight(.semibold))
                        .foregroundStyle(.primary)
                        .padding(.horizontal, 7)
                        .padding(.vertical, 3)
                        .background(Color.primary.opacity(0.07), in: Capsule())

                    if let usageCount, usageCount > 0 {
                        Text("\(usageCount)箇所")
                            .font(.caption2.monospacedDigit().weight(.medium))
                            .foregroundStyle(.secondary)
                            .padding(.horizontal, 7)
                            .padding(.vertical, 3)
                            .background(Color.primary.opacity(0.06), in: Capsule())
                    }

                    Spacer()

                    Text(activeHex)
                        .font(.caption.monospaced())
                        .foregroundStyle(.secondary)
                    ColorPicker("", selection: colorBinding, supportsOpacity: true)
                        .labelsHidden()
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 6)
                .background(Color.primary.opacity(0.05), in: RoundedRectangle(cornerRadius: 8, style: .continuous))

                HStack(spacing: 8) {
                    colorSwatchPill(label: "Light", hex: pair.light, active: !isDark)
                    colorSwatchPill(label: "Dark", hex: pair.dark, active: isDark)
                }
            }
        } else if let tokenCategory = TokenCategory(rawValue: category), tokenCategory == .space || tokenCategory == .radius {
            let range: ClosedRange<Double> = tokenCategory == .space ? 0...64 : 0...40
            let currentVal = client.effectiveNumberToken(category: tokenCategory, name: tokenName) ?? (extractNumber(from: effectiveValue) ?? 12)
            let sliderBinding = Binding<Double>(
                get: { min(max(currentVal, range.lowerBound), range.upperBound) },
                set: { newVal in
                    let rounded = newVal.rounded()
                    client.setLiveNumberTokenOverride(
                        category: tokenCategory,
                        name: tokenName,
                        value: rounded,
                        broadcast: true
                    )
                }
            )

            HStack(spacing: 8) {
                Slider(value: sliderBinding, in: range) { editing in
                    if editing {
                        client.setDragLock(true)
                    } else {
                        let finalVal = (client.effectiveNumberToken(category: tokenCategory, name: tokenName) ?? currentVal).rounded()
                        client.commitEdit(ops: [
                            .updateNumberToken(category: tokenCategory, name: tokenName, value: finalVal)
                        ])
                        client.setDragLock(false)
                    }
                }
                .tint(Color.accentColor)

                HStack(spacing: 3) {
                    Text("\(Int(currentVal.rounded()))")
                        .font(.caption.monospacedDigit())
                        .foregroundStyle(.primary)
                    Text(prop.name == "shadow" ? "%" : "pt")
                        .font(.caption2)
                        .foregroundStyle(.secondary)
                }
                .padding(.horizontal, 8)
                .padding(.vertical, 5)
                .background(Color.primary.opacity(0.06), in: RoundedRectangle(cornerRadius: 7, style: .continuous))
            }
        }
    }

    @ViewBuilder
    private func detachOrSwitchTokenSection(category: String, currentTokenName: String) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            if let cat = TokenCategory(rawValue: category) {
                tokenPickerRow(category: cat, activeTokenName: currentTokenName)
            }

            if category == "color" {
                let currentHex = extractHex(from: effectiveValue, colorScheme: activeColorScheme) ?? "#2563EB"
                let detachBinding = Binding<Color>(
                    get: { Color(refinelHex: currentHex) ?? .accentColor },
                    set: { newColor in
                        let hex = newColor.toHexString()
                        guard hex.caseInsensitiveCompare(currentHex) != .orderedSame else { return }
                        client.setDragLock(true)
                        client.setLiveNodePropOverride(
                            nodeID: targetNodeID,
                            prop: prop.name,
                            value: .color(light: hex, dark: hex),
                            broadcast: true
                        )
                        client.scheduleDebouncedCommit(
                            key: "detach:\(targetNodeID):\(prop.name)",
                            delayMilliseconds: 350,
                            releaseDragLockAfterCommit: true,
                            ops: [.setNodePropLiteral(nodeId: targetNodeID, prop: prop.name, value: .str(hex))]
                        )
                    }
                )
                HStack(spacing: 8) {
                    Text("直接指定")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                    Spacer()
                    Text(currentHex)
                        .font(.caption.monospaced())
                        .foregroundStyle(.secondary)
                    ColorPicker("", selection: detachBinding, supportsOpacity: true)
                        .labelsHidden()
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 6)
                .background(Color.primary.opacity(0.05), in: RoundedRectangle(cornerRadius: 8, style: .continuous))
            } else {
                let range = sliderRange(for: prop.name)
                let currentVal = extractNumber(from: effectiveValue) ?? 12
                let detachBinding = Binding<Double>(
                    get: { min(max(currentVal, range.lowerBound), range.upperBound) },
                    set: { newValue in
                        let rounded = newValue.rounded()
                        client.setLiveNodePropOverride(
                            nodeID: targetNodeID,
                            prop: prop.name,
                            value: .number(value: rounded),
                            broadcast: true
                        )
                    }
                )
                HStack(spacing: 8) {
                    Slider(value: detachBinding, in: range) { editing in
                        if editing {
                            client.setDragLock(true)
                        } else {
                            let finalVal = (extractNumber(from: client.effectiveValue(for: node.id, prop: prop)) ?? currentVal).rounded()
                            client.commitEdit(ops: [
                                .setNodePropLiteral(nodeId: targetNodeID, prop: prop.name, value: .int(Int64(finalVal)))
                            ])
                            client.setDragLock(false)
                        }
                    }
                    .tint(Color.accentColor)

                    HStack(spacing: 3) {
                        Text("\(Int(currentVal.rounded()))")
                            .font(.caption.monospacedDigit())
                            .foregroundStyle(.primary)
                        Text("pt")
                            .font(.caption2)
                            .foregroundStyle(.secondary)
                    }
                    .padding(.horizontal, 8)
                    .padding(.vertical, 5)
                    .background(Color.primary.opacity(0.06), in: RoundedRectangle(cornerRadius: 7, style: .continuous))
                }
            }
        }
    }

    // MARK: - Expression Editor

    private func expressionEditor(source: String) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 6) {
                Image(systemName: "lock.fill")
                    .font(.caption2)
                    .foregroundStyle(.secondary)
                Text(source)
                    .font(.system(.caption, design: .monospaced))
                    .foregroundStyle(.primary)
                    .textSelection(.enabled)
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 8)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Color.primary.opacity(0.05), in: RoundedRectangle(cornerRadius: 8, style: .continuous))

            aiRequestSection(placeholder: "AIへの変更依頼を入力")
        }
    }

    private func aiRequestSection(placeholder: String) -> some View {
        HStack(spacing: 8) {
            TextField(placeholder, text: $aiNote)
                .textFieldStyle(.plain)
                .font(.caption)
                .padding(.horizontal, 10)
                .padding(.vertical, 7)
                .background(Color.primary.opacity(0.06), in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                .onSubmit {
                    submitPropertyAIRequest()
                }

            let isEmpty = aiNote.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            Button {
                submitPropertyAIRequest()
            } label: {
                Text("送信")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(isEmpty ? Color.secondary : Color.white)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 7)
                    .background(
                        isEmpty ? Color.primary.opacity(0.06) : Color.accentColor,
                        in: RoundedRectangle(cornerRadius: 8, style: .continuous)
                    )
            }
            .buttonStyle(
                RefinelSpringButtonStyle(
                    shape: RoundedRectangle(cornerRadius: 8, style: .continuous),
                    isAccent: !isEmpty
                )
            )
            .disabled(isEmpty)
            .animation(RefinelMotion.hoverTransition, value: isEmpty)
        }
    }

    private func submitPropertyAIRequest() {
        let trimmed = aiNote.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        client.sendAIRequest(nodeID: node.id, property: prop.name, note: trimmed)
        aiNote = ""
    }

    // MARK: - Token Pickers & Helpers

    @ViewBuilder
    private func tokenPickerRow(category: TokenCategory, activeTokenName: String?) -> some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 6) {
                switch category {
                case .color:
                    ForEach(tokens.colors) { tok in
                        let isCurrent = tok.name == activeTokenName
                        let swatchHex = activeColorScheme == .dark ? tok.dark : tok.light
                        Button {
                            client.commitEdit(ops: [
                                .setNodePropToken(nodeId: targetNodeID, prop: prop.name, tokenRef: ":color/\(tok.name)")
                            ])
                        } label: {
                            HStack(spacing: 5) {
                                Circle()
                                    .fill(Color(refinelHex: swatchHex) ?? .gray)
                                    .frame(width: 11, height: 11)
                                    .shadow(color: Color.black.opacity(0.18), radius: 1.5, y: 0.5)
                                Text(tok.name)
                                    .font(.caption2.monospaced().weight(isCurrent ? .semibold : .medium))
                            }
                            .foregroundStyle(isCurrent ? .white : .primary)
                            .padding(.horizontal, 9)
                            .padding(.vertical, 5)
                            .background(
                                isCurrent ? Color.accentColor : Color.primary.opacity(0.06),
                                in: Capsule()
                            )
                        }
                        .buttonStyle(RefinelSpringButtonStyle(shape: Capsule(), isAccent: isCurrent))
                    }

                case .space:
                    ForEach(tokens.spaces) { tok in
                        let isCurrent = tok.name == activeTokenName
                        Button {
                            client.commitEdit(ops: [
                                .setNodePropToken(nodeId: targetNodeID, prop: prop.name, tokenRef: ":space/\(tok.name)")
                            ])
                        } label: {
                            Text("\(tok.name) \(Int(tok.value))")
                                .font(.caption2.monospaced().weight(isCurrent ? .semibold : .medium))
                                .foregroundStyle(isCurrent ? .white : .primary)
                                .padding(.horizontal, 9)
                                .padding(.vertical, 5)
                                .background(
                                    isCurrent ? Color.accentColor : Color.primary.opacity(0.06),
                                    in: Capsule()
                                )
                        }
                        .buttonStyle(RefinelSpringButtonStyle(shape: Capsule(), isAccent: isCurrent))
                    }

                case .radius:
                    ForEach(tokens.radii) { tok in
                        let isCurrent = tok.name == activeTokenName
                        Button {
                            client.commitEdit(ops: [
                                .setNodePropToken(nodeId: targetNodeID, prop: prop.name, tokenRef: ":radius/\(tok.name)")
                            ])
                        } label: {
                            Text("\(tok.name) \(Int(tok.value))")
                                .font(.caption2.monospaced().weight(isCurrent ? .semibold : .medium))
                                .foregroundStyle(isCurrent ? .white : .primary)
                                .padding(.horizontal, 9)
                                .padding(.vertical, 5)
                                .background(
                                    isCurrent ? Color.accentColor : Color.primary.opacity(0.06),
                                    in: Capsule()
                                )
                        }
                        .buttonStyle(RefinelSpringButtonStyle(shape: Capsule(), isAccent: isCurrent))
                    }
                }
            }
            .animation(RefinelMotion.selectionSnappy, value: activeTokenName)
        }
    }

    private func colorSwatchPill(label: String, hex: String, active: Bool) -> some View {
        HStack(spacing: 5) {
            Circle()
                .fill(Color(refinelHex: hex) ?? .gray)
                .frame(width: 10, height: 10)
                .shadow(color: Color.black.opacity(0.18), radius: 1.5, y: 0.5)
            Text("\(label) \(hex)")
                .font(.caption2.monospaced())
                .lineLimit(1)
                .minimumScaleFactor(0.85)
                .foregroundStyle(active ? .primary : .secondary)
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 4)
        .background(
            Color.primary.opacity(active ? 0.08 : 0.04),
            in: Capsule()
        )
        .animation(RefinelMotion.selectionSnappy, value: active)
    }

    private func isColorProperty(_ name: String) -> Bool {
        name == "bg" || name == "color" || name == "border-color"
    }

    private func isNumericProperty(_ name: String) -> Bool {
        ["size", "padding", "gap", "radius", "shadow", "border", "width", "height"].contains(name)
    }

    private func suggestedTokenCategory(for propName: String) -> TokenCategory? {
        switch propName {
        case "bg", "color", "border-color": return .color
        case "padding", "gap", "border": return tokens.spaces.isEmpty ? nil : .space
        case "radius": return tokens.radii.isEmpty ? nil : .radius
        default: return nil
        }
    }

    private func sliderRange(for propName: String) -> ClosedRange<Double> {
        switch propName {
        case "size": return 8...72
        case "padding", "gap": return 0...64
        case "radius": return 0...40
        case "border": return 0...24
        case "shadow": return 0...100
        case "width", "height": return 0...400
        default: return 0...100
        }
    }

    private func numericRange(for value: ResolvedPropValue, propName: String) -> ClosedRange<Double> {
        if case .percent = value { return 0...100 }
        return sliderRange(for: propName)
    }

    private func alignOptions(for kind: String) -> [String] {
        switch kind {
        case "text", "text-field": return ["leading", "center", "trailing"]
        default: return ["center"]
        }
    }

    private func extractHex(from value: ResolvedPropValue, colorScheme: ColorScheme) -> String? {
        switch value {
        case .color(let light, let dark):
            return colorScheme == .dark ? dark : light
        case .string(let s):
            return s
        default:
            return nil
        }
    }

    private func extractNumber(from value: ResolvedPropValue) -> Double? {
        guard case .number(let n) = value else { return nil }
        return n
    }

    private func extractIconName(from value: ResolvedPropValue) -> String? {
        switch value {
        case .icon(let name):
            return RefinelIcons.normalize(name)
        case .keyword(let kw):
            return RefinelIcons.normalize(kw)
        default:
            return nil
        }
    }
}

// MARK: - Font Property Editor (Presets + Custom Font Menu & Input)

private struct FontPropertyEditor: View {
    let nodeID: String
    let propName: String
    let effectiveValue: ResolvedPropValue
    let client: RefinelDevClient

    @State private var customFontDraft: String = ""
    @FocusState private var isCustomFieldFocused: Bool

    private static let presets: [(keyword: String, label: String)] = [
        ("system", "System"),
        ("rounded", "Rounded"),
        ("serif", "Serif"),
        ("mono", "Mono")
    ]

    private static let curatedCustomFonts: [String] = [
        "Helvetica Neue",
        "Avenir Next",
        "Georgia",
        "Menlo",
        "Hiragino Sans",
        "Futura",
        "Baskerville",
        "Gill Sans",
        "Palatino",
        "Courier New"
    ]

    #if canImport(AppKit)
    private var installedSystemFonts: [String] {
        NSFontManager.shared.availableFontFamilies.sorted()
    }
    #endif

    private var activePresetKeyword: String? {
        guard case .keyword(let raw) = effectiveValue else { return nil }
        return RefinelTypography.canonicalPresetDesign(RefinelTypography.normalizeKeyword(raw) ?? raw)
    }

    private var activeCustomFontName: String? {
        guard case .string(let raw) = effectiveValue else { return nil }
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.isEmpty ? nil : trimmed
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            RefinelSegmentedControl(
                options: Self.presets.map { RefinelSegmentedOption(value: $0.keyword, title: $0.label) },
                selection: activePresetKeyword,
                style: .rounded(cornerRadius: 9),
                fontSize: 12,
                horizontalPadding: 6,
                verticalPadding: 6,
                minimumScaleFactor: 0.8,
                expandsEqually: true
            ) { keyword in
                selectPreset(keyword)
            }

            HStack(spacing: 6) {
                Menu {
                    ForEach(Self.curatedCustomFonts, id: \.self) { fontName in
                        Button {
                            selectCustomFont(fontName)
                        } label: {
                            if activeCustomFontName == fontName {
                                Label(fontName, systemImage: "checkmark")
                            } else {
                                Text(fontName)
                            }
                        }
                    }
                    #if canImport(AppKit)
                    let systemFonts = installedSystemFonts
                    if !systemFonts.isEmpty {
                        Menu("システムフォント") {
                            ForEach(systemFonts, id: \.self) { family in
                                Button(family) {
                                    selectCustomFont(family)
                                }
                            }
                        }
                    }
                    #endif
                } label: {
                    HStack(spacing: 5) {
                        Text(activeCustomFontName ?? "カスタム")
                            .font(.caption.weight(activeCustomFontName != nil ? .semibold : .medium))
                            .lineLimit(1)
                        Image(systemName: "chevron.up.chevron.down")
                            .font(.system(size: 9, weight: .semibold))
                            .foregroundStyle(activeCustomFontName != nil ? AnyShapeStyle(.white.opacity(0.85)) : AnyShapeStyle(.secondary))
                    }
                    .foregroundStyle(activeCustomFontName != nil ? .white : .primary)
                    .padding(.horizontal, 10)
                    .padding(.vertical, 7)
                    .background(
                        activeCustomFontName != nil ? Color.accentColor : Color.primary.opacity(0.06),
                        in: RoundedRectangle(cornerRadius: 8, style: .continuous)
                    )
                    .refinelHoverSurface(
                        in: RoundedRectangle(cornerRadius: 8, style: .continuous),
                        isAccent: activeCustomFontName != nil
                    )
                }
                #if os(macOS)
                .menuStyle(.button)
                .buttonStyle(.plain)
                .menuIndicator(.hidden)
                #endif
                .fixedSize()

                TextField("フォント名", text: $customFontDraft)
                    .textFieldStyle(.plain)
                    .font(.caption)
                    .focused($isCustomFieldFocused)
                    .padding(.horizontal, 10)
                    .padding(.vertical, 7)
                    .background(Color.primary.opacity(0.06), in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                    .onChange(of: customFontDraft) { _, newValue in
                        guard isCustomFieldFocused else { return }
                        let trimmed = newValue.trimmingCharacters(in: .whitespacesAndNewlines)
                        let key = "font:\(nodeID):\(propName)"
                        guard !trimmed.isEmpty, trimmed != activeCustomFontName else {
                            client.cancelDebouncedCommit(key: key)
                            return
                        }
                        client.setLiveNodePropOverride(
                            nodeID: nodeID,
                            prop: propName,
                            value: .string(value: trimmed),
                            broadcast: true
                        )
                        client.scheduleDebouncedCommit(
                            key: key,
                            delayMilliseconds: 450,
                            ops: [
                                .setNodePropLiteral(nodeId: nodeID, prop: propName, value: .str(trimmed))
                            ]
                        )
                    }
                    .onSubmit {
                        commitCustomFontDraft()
                    }
                    .onChange(of: isCustomFieldFocused) { _, focused in
                        if !focused {
                            commitCustomFontDraft()
                        }
                    }
            }
        }
        .onAppear {
            customFontDraft = activeCustomFontName ?? ""
        }
        .onChange(of: effectiveValue) { _, _ in
            if !isCustomFieldFocused {
                customFontDraft = activeCustomFontName ?? ""
            }
        }
    }

    private func selectPreset(_ keyword: String) {
        isCustomFieldFocused = false
        customFontDraft = ""
        client.setLiveNodePropOverride(nodeID: nodeID, prop: propName, value: .keyword(value: keyword))
        client.commitEdit(ops: [
            .setNodePropLiteral(nodeId: nodeID, prop: propName, value: .keyword(keyword))
        ])
    }

    private func selectCustomFont(_ fontName: String) {
        isCustomFieldFocused = false
        customFontDraft = fontName
        client.setLiveNodePropOverride(nodeID: nodeID, prop: propName, value: .string(value: fontName))
        client.commitEdit(ops: [
            .setNodePropLiteral(nodeId: nodeID, prop: propName, value: .str(fontName))
        ])
    }

    private func commitCustomFontDraft() {
        client.cancelDebouncedCommit(key: "font:\(nodeID):\(propName)")
        let trimmed = customFontDraft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty, trimmed != activeCustomFontName else { return }
        client.setLiveNodePropOverride(nodeID: nodeID, prop: propName, value: .string(value: trimmed))
        client.commitEdit(ops: [
            .setNodePropLiteral(nodeId: nodeID, prop: propName, value: .str(trimmed))
        ])
    }
}

// MARK: - Weight Property Editor (Discrete Slider + Step Selector)

private struct WeightPropertyEditor: View {
    let nodeID: String
    let propName: String
    let effectiveValue: ResolvedPropValue
    let client: RefinelDevClient

    private static let allOrderedWeights: [(keyword: String, label: String, primary: Bool)] = [
        ("ultra-light", "UltraLight", false),
        ("thin", "Thin", false),
        ("light", "Light", true),
        ("regular", "Regular", true),
        ("medium", "Medium", true),
        ("semibold", "Semibold", true),
        ("bold", "Bold", true),
        ("heavy", "Heavy", false),
        ("black", "Black", true)
    ]

    private var currentKeyword: String {
        if case .keyword(let raw) = effectiveValue,
           let normalized = RefinelTypography.normalizeKeyword(raw)?.lowercased() {
            switch normalized {
            case "ultralight": return "ultra-light"
            case "semi-bold": return "semibold"
            default: return normalized
            }
        }
        return "regular"
    }

    private var activeSteps: [(keyword: String, label: String)] {
        Self.allOrderedWeights
            .filter { $0.primary || $0.keyword == currentKeyword }
            .map { ($0.keyword, $0.label) }
    }

    var body: some View {
        let steps = activeSteps
        let currentIndex = steps.firstIndex(where: { $0.keyword == currentKeyword }) ?? 1

        let columns = [
            GridItem(.flexible(), spacing: 5),
            GridItem(.flexible(), spacing: 5),
            GridItem(.flexible(), spacing: 5)
        ]

        VStack(alignment: .leading, spacing: 8) {
            RefinelSteppedTrackSlider(
                stepCount: steps.count,
                selectedIndex: currentIndex,
                onStepChanged: { nextIndex in
                    let clamped = min(max(nextIndex, 0), steps.count - 1)
                    let selectedKeyword = steps[clamped].keyword
                    guard selectedKeyword != currentKeyword else { return }
                    client.setLiveNodePropOverride(
                        nodeID: nodeID,
                        prop: propName,
                        value: .keyword(value: selectedKeyword),
                        broadcast: true
                    )
                },
                onCommit: { finalIndex in
                    let clamped = min(max(finalIndex, 0), steps.count - 1)
                    let latestWeight = steps[clamped].keyword
                    client.commitEdit(ops: [
                        .setNodePropLiteral(nodeId: nodeID, prop: propName, value: .keyword(latestWeight))
                    ])
                },
                onEditingChanged: { editing in
                    client.setDragLock(editing)
                }
            )

            LazyVGrid(columns: columns, spacing: 5) {
                ForEach(steps, id: \.keyword) { step in
                    let isSelected = step.keyword == currentKeyword
                    Button {
                        client.setLiveNodePropOverride(
                            nodeID: nodeID,
                            prop: propName,
                            value: .keyword(value: step.keyword)
                        )
                        client.commitEdit(ops: [
                            .setNodePropLiteral(nodeId: nodeID, prop: propName, value: .keyword(step.keyword))
                        ])
                    } label: {
                        Text(step.label)
                            .font(.caption2.weight(isSelected ? .semibold : .medium))
                            .foregroundStyle(isSelected ? .white : .primary)
                            .frame(maxWidth: .infinity)
                            .padding(.vertical, 6)
                            .background(
                                isSelected ? Color.accentColor : Color.primary.opacity(0.06),
                                in: RoundedRectangle(cornerRadius: 7, style: .continuous)
                            )
                    }
                    .buttonStyle(
                        RefinelSpringButtonStyle(
                            shape: RoundedRectangle(cornerRadius: 7, style: .continuous),
                            isAccent: isSelected
                        )
                    )
                }
            }
            .animation(RefinelMotion.selectionSnappy, value: currentKeyword)
        }
    }
}

// MARK: - Numeric Property Editor (60fps Slider + Direct Numeric Input)

private struct NumericPropertyEditor: View {
    let nodeID: String
    let prop: ResolvedProp
    let effectiveValue: ResolvedPropValue
    let range: ClosedRange<Double>
    let tokens: TokensSnapshot
    let suggestedTokenCategory: TokenCategory?
    let client: RefinelDevClient

    @State private var numericDraft: String = ""
    @State private var didDragSlider: Bool = false
    @FocusState private var isNumericFieldFocused: Bool

    private var isPercentValue: Bool {
        if case .percent = effectiveValue { return true }
        return false
    }

    private var currentNumber: Double {
        switch effectiveValue {
        case .number(let n), .percent(let n):
            return n
        default:
            return 0
        }
    }

    private var unitLabel: String {
        prop.name == "shadow" || isPercentValue ? "%" : "pt"
    }

    private var minAllowed: Double {
        prop.name == "size" ? 1 : 0
    }

    private var maxAllowed: Double {
        if isPercentValue { return 100 }
        if prop.name == "size" { return 240 }
        if prop.name == "shadow" { return 100 }
        return 1200
    }

    private func liveValue(_ value: Double) -> ResolvedPropValue {
        isPercentValue ? .percent(value: value) : .number(value: value)
    }

    private func literalValue(_ value: Double) -> LiteralValue {
        if isPercentValue {
            return .percent(value)
        }
        return value.truncatingRemainder(dividingBy: 1) == 0
            ? .int(Int64(value.rounded()))
            : .float(value)
    }

    var body: some View {
        let sliderBinding = Binding<Double>(
            get: { min(max(currentNumber, range.lowerBound), range.upperBound) },
            set: { newValue in
                let rounded = newValue.rounded()
                guard abs(rounded - currentNumber) > 0.001 else { return }
                didDragSlider = true
                client.setLiveNodePropOverride(
                    nodeID: nodeID,
                    prop: prop.name,
                    value: liveValue(rounded),
                    broadcast: true
                )
                if !isNumericFieldFocused {
                    numericDraft = formatNumber(rounded)
                }
            }
        )

        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                Slider(value: sliderBinding, in: range) { editing in
                    if editing {
                        client.setDragLock(true)
                    } else {
                        if didDragSlider {
                            didDragSlider = false
                            let latest: Double = {
                                let effective = client.effectiveValue(for: nodeID, prop: prop)
                                switch effective {
                                case .number(let n), .percent(let n):
                                    return n.rounded()
                                default:
                                    return currentNumber.rounded()
                                }
                            }()
                            client.commitEdit(ops: [
                                .setNodePropLiteral(nodeId: nodeID, prop: prop.name, value: literalValue(latest))
                            ])
                        }
                        client.setDragLock(false)
                    }
                }
                .tint(Color.accentColor)

                HStack(spacing: 3) {
                    TextField("", text: $numericDraft)
                        .textFieldStyle(.plain)
                        .font(.caption.monospacedDigit())
                        .multilineTextAlignment(.trailing)
                        .focused($isNumericFieldFocused)
                        .frame(width: 40)
                        .onChange(of: numericDraft) { _, newValue in
                            guard isNumericFieldFocused else { return }
                            let trimmed = newValue.trimmingCharacters(in: .whitespacesAndNewlines)
                            let key = "num:\(nodeID):\(prop.name)"
                            guard !trimmed.isEmpty, trimmed != "-", trimmed != ".", trimmed != "-.", !trimmed.hasSuffix("."),
                                  let parsed = Double(trimmed), parsed.isFinite else {
                                client.cancelDebouncedCommit(key: key)
                                return
                            }
                            let clamped = min(max(parsed, minAllowed), maxAllowed)
                            client.setLiveNodePropOverride(
                                nodeID: nodeID,
                                prop: prop.name,
                                value: liveValue(clamped),
                                broadcast: true
                            )
                            guard abs(clamped - currentNumber) > 0.001 else {
                                client.cancelDebouncedCommit(key: key)
                                return
                            }
                            let literal = literalValue(clamped)
                            client.scheduleDebouncedCommit(
                                key: key,
                                delayMilliseconds: 350,
                                ops: [
                                    .setNodePropLiteral(nodeId: nodeID, prop: prop.name, value: literal)
                                ]
                            )
                        }
                        .onSubmit {
                            commitNumericDraft()
                        }
                        .onChange(of: isNumericFieldFocused) { _, focused in
                            if !focused {
                                commitNumericDraft()
                            }
                        }

                    Text(unitLabel)
                        .font(.caption2)
                        .foregroundStyle(.secondary)
                }
                .padding(.horizontal, 8)
                .padding(.vertical, 5)
                .background(Color.primary.opacity(0.06), in: RoundedRectangle(cornerRadius: 7, style: .continuous))
            }

            if let cat = suggestedTokenCategory {
                numericTokenStrip(category: cat)
            }
        }
        .onAppear {
            numericDraft = formatNumber(currentNumber)
        }
        .onChange(of: currentNumber) { _, newVal in
            if !isNumericFieldFocused {
                numericDraft = formatNumber(newVal)
            }
        }
    }

    @ViewBuilder
    private func numericTokenStrip(category: TokenCategory) -> some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 6) {
                switch category {
                case .space:
                    ForEach(tokens.spaces) { tok in
                        Button {
                            client.commitEdit(ops: [
                                .setNodePropToken(nodeId: nodeID, prop: prop.name, tokenRef: ":space/\(tok.name)")
                            ])
                        } label: {
                            Text("\(tok.name) \(Int(tok.value))")
                                .font(.caption2.monospaced().weight(.medium))
                                .foregroundStyle(.primary)
                                .padding(.horizontal, 9)
                                .padding(.vertical, 5)
                                .background(Color.primary.opacity(0.06), in: Capsule())
                        }
                        .buttonStyle(RefinelSpringButtonStyle(shape: Capsule()))
                    }
                case .radius:
                    ForEach(tokens.radii) { tok in
                        Button {
                            client.commitEdit(ops: [
                                .setNodePropToken(nodeId: nodeID, prop: prop.name, tokenRef: ":radius/\(tok.name)")
                            ])
                        } label: {
                            Text("\(tok.name) \(Int(tok.value))")
                                .font(.caption2.monospaced().weight(.medium))
                                .foregroundStyle(.primary)
                                .padding(.horizontal, 9)
                                .padding(.vertical, 5)
                                .background(Color.primary.opacity(0.06), in: Capsule())
                        }
                        .buttonStyle(RefinelSpringButtonStyle(shape: Capsule()))
                    }
                case .color:
                    EmptyView()
                }
            }
        }
    }

    private func commitNumericDraft() {
        client.cancelDebouncedCommit(key: "num:\(nodeID):\(prop.name)")
        let trimmed = numericDraft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let parsed = Double(trimmed) else {
            numericDraft = formatNumber(currentNumber)
            return
        }
        let clamped = min(max(parsed, minAllowed), maxAllowed)
        guard abs(clamped - currentNumber) > 0.001 else {
            numericDraft = formatNumber(currentNumber)
            return
        }
        numericDraft = formatNumber(clamped)
        client.setLiveNodePropOverride(nodeID: nodeID, prop: prop.name, value: liveValue(clamped))
        let literal = literalValue(clamped)
        client.commitEdit(ops: [
            .setNodePropLiteral(nodeId: nodeID, prop: prop.name, value: literal)
        ])
    }

    private func formatNumber(_ value: Double) -> String {
        if value.truncatingRemainder(dividingBy: 1) == 0 {
            return "\(Int(value.rounded()))"
        }
        return String(format: "%.1f", value)
    }
}
#endif
