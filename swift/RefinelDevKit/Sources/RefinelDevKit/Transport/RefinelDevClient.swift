import Foundation
import Observation
import SwiftUI

public enum RefinelConnectionState: Equatable, Sendable {
    case disconnected
    case connecting
    case connected
    case reconnecting(attempt: Int, reason: String?)

    public var label: String {
        switch self {
        case .disconnected:
            return "未接続"
        case .connecting:
            return "接続中"
        case .connected:
            return "接続済み"
        case .reconnecting:
            return "再接続中"
        }
    }

    public var isConnected: Bool {
        if case .connected = self {
            return true
        }
        return false
    }
}

public enum RefinelColorSchemePreference: String, CaseIterable, Identifiable, Sendable {
    case system
    case light
    case dark

    public var id: String { rawValue }

    public var label: String {
        switch self {
        case .system: return "Auto"
        case .light: return "Light"
        case .dark: return "Dark"
        }
    }

    public var symbolName: String {
        switch self {
        case .system: return "circle.lefthalf.filled"
        case .light: return "sun.max.fill"
        case .dark: return "moon.fill"
        }
    }

    public var helpLabel: String {
        switch self {
        case .system: return "外観 自動"
        case .light: return "外観 ライト"
        case .dark: return "外観 ダーク"
        }
    }

    public var next: RefinelColorSchemePreference {
        switch self {
        case .system: return .light
        case .light: return .dark
        case .dark: return .system
        }
    }

    public var preferredColorScheme: ColorScheme? {
        switch self {
        case .system: return nil
        case .light: return .light
        case .dark: return .dark
        }
    }
}

public enum RefinelInspectorPresentation: String, CaseIterable, Identifiable, Sendable {
    case popover
    case sidePanel

    public var id: String { rawValue }
}

public typealias LiveColorPair = RefinelColorPair

@MainActor
@Observable
public final class RefinelDevClient {
    public let wsURL: URL
    public let realCapabilityExecutor: any RefinelCapabilityExecutor
    public let mockClipboard: MockClipboardCapability

    public private(set) var snapshot: RuntimeSnapshot?
    public private(set) var sourceCode: String = ""
    public private(set) var connectionState: RefinelConnectionState = .disconnected
    public private(set) var canUndo: Bool = false
    public private(set) var canRedo: Bool = false
    public private(set) var variantsActive: Bool = false
    public private(set) var variants: [VariantSnapshot] = []
    public private(set) var animationReplayTokens: [String: Int] = [:]

    public var isPinnedEditMode: Bool = false
    public var isOptionKeyHeld: Bool = false

    public var isEditMode: Bool {
        #if os(iOS)
        return false
        #else
        return isPinnedEditMode || isOptionKeyHeld
        #endif
    }

    public var inspectorPresentation: RefinelInspectorPresentation = .popover
    public var isNativeTextEditingActive: Bool = false
    public var colorSchemeOverride: RefinelColorSchemePreference = .system
    public var mockCapabilitiesEnabled: Bool = false {
        didSet {
            guard oldValue != mockCapabilitiesEnabled else { return }
            sendClientMessage(.setMockMode(enabled: mockCapabilitiesEnabled))
        }
    }

    public var selectedNodeID: String?
    public var selectedProperty: String?
    public var aiRequestNote: String = ""
    public var lastWritebackToast: String?
    public var lastErrorMessage: String?

    /// Opt-in UI test scroll anchor populated only when `REFINEL_UI_TEST_SCROLL_TO` is set.
    public var uiTestScrollTarget: String?
    public private(set) var isUITestMode: Bool = false

    #if !os(iOS)
    private var pendingUITestSelectNodeID: String?
    #endif

    /// 60fps in-memory overrides applied directly during drag/edit without WebSocket spam or state reset.
    public var liveNodeOverrides: [String: [String: ResolvedPropValue]] = [:]
    public var liveColorTokenOverrides: [String: RefinelColorPair] = [:]
    /// Keyed by `"\(category.rawValue)/\(name)"`, e.g. `"space/md"` or `"radius/md"`.
    public var liveNumberTokenOverrides: [String: Double] = [:]

    /// 60fps remote preview overrides streamed from PC GPUI Studio or peer devices via `ServerMessage.previewPatch`.
    public var remotePreviewOverrides: RefinelPreviewOverlay = RefinelPreviewOverlay()

    /// Drag-lock coordination state preventing concurrent AI edits while a human is dragging.
    public private(set) var isLocalDragLocked: Bool = false
    public private(set) var isRemoteDragLocked: Bool = false
    public var isDragLocked: Bool {
        isLocalDragLocked || isRemoteDragLocked
    }

    /// Optional outgoing message hook used by tests or custom transports.
    public var outgoingMessageHandler: (@MainActor (ClientMessage) async -> Void)?

    private var urlSession: URLSession?
    private var webSocketTask: URLSessionWebSocketTask?
    private var connectionLoopTask: Task<Void, Never>?
    private var toastClearTask: Task<Void, Never>?
    private var debouncedCommitTasks: [String: Task<Void, Never>] = [:]
    private var previewBroadcastTask: Task<Void, Never>?
    private var lastPreviewBroadcastDate: Date = .distantPast
    private var isShouldStayConnected: Bool = false
    private let encoder = JSONEncoder()
    private let decoder = JSONDecoder()

    public init(
        wsURL: URL = URL(string: "ws://127.0.0.1:4190/ws")!,
        realCapabilityExecutor: any RefinelCapabilityExecutor = ClipboardCapability(),
        mockClipboard: MockClipboardCapability = MockClipboardCapability()
    ) {
        self.wsURL = wsURL
        self.realCapabilityExecutor = realCapabilityExecutor
        self.mockClipboard = mockClipboard
    }

    /// Applies opt-in UI test scenario environment variables when present.
    /// Completely inert during normal usage when none of the `REFINEL_UI_TEST_*` variables are set.
    public func applyUITestEnvironment(_ environment: [String: String] = ProcessInfo.processInfo.environment) {
        var appliedAny = false

        if let rawScheme = environment["REFINEL_UI_TEST_SCHEME"]?
            .trimmingCharacters(in: .whitespacesAndNewlines)
            .lowercased(),
           !rawScheme.isEmpty {
            switch rawScheme {
            case "light":
                colorSchemeOverride = .light
                appliedAny = true
            case "dark":
                colorSchemeOverride = .dark
                appliedAny = true
            case "system", "auto":
                colorSchemeOverride = .system
                appliedAny = true
            default:
                break
            }
        }

        if let rawPresentation = environment["REFINEL_UI_TEST_PRESENTATION"]?
            .trimmingCharacters(in: .whitespacesAndNewlines)
            .lowercased(),
           !rawPresentation.isEmpty {
            switch rawPresentation {
            case "popover":
                inspectorPresentation = .popover
                appliedAny = true
            case "sidepanel", "side-panel", "side_panel", "side":
                inspectorPresentation = .sidePanel
                appliedAny = true
            default:
                break
            }
        }

        #if !os(iOS)
        var explicitEditMode: Bool?
        if let rawEditMode = environment["REFINEL_UI_TEST_EDIT_MODE"]?
            .trimmingCharacters(in: .whitespacesAndNewlines)
            .lowercased(),
           !rawEditMode.isEmpty {
            switch rawEditMode {
            case "1", "true", "yes", "edit":
                explicitEditMode = true
                appliedAny = true
            case "0", "false", "no", "run":
                explicitEditMode = false
                appliedAny = true
            default:
                break
            }
        }

        if let rawScrollTarget = environment["REFINEL_UI_TEST_SCROLL_TO"]?
            .trimmingCharacters(in: .whitespacesAndNewlines),
           !rawScrollTarget.isEmpty {
            uiTestScrollTarget = rawScrollTarget
            appliedAny = true
        }

        if let rawSelect = environment["REFINEL_UI_TEST_SELECT"]?
            .trimmingCharacters(in: .whitespacesAndNewlines),
           !rawSelect.isEmpty {
            appliedAny = true
            isPinnedEditMode = explicitEditMode ?? true
            if let snapshot, snapshot.tree.findNode(id: rawSelect) != nil {
                pendingUITestSelectNodeID = nil
                selectNode(rawSelect)
            } else {
                pendingUITestSelectNodeID = rawSelect
            }
        } else if let explicitEditMode {
            isPinnedEditMode = explicitEditMode
        }
        #endif

        if appliedAny {
            isUITestMode = true
        }
    }

    // MARK: - Connection Management

    public func connect() {
        guard !isShouldStayConnected else { return }
        isShouldStayConnected = true
        connectionState = .connecting
        connectionLoopTask?.cancel()
        connectionLoopTask = Task { @MainActor [weak self] in
            await self?.runConnectionLoop()
        }
    }

    public func disconnect() {
        isShouldStayConnected = false
        connectionLoopTask?.cancel()
        connectionLoopTask = nil
        toastClearTask?.cancel()
        toastClearTask = nil
        for (_, task) in debouncedCommitTasks {
            task.cancel()
        }
        debouncedCommitTasks.removeAll()
        previewBroadcastTask?.cancel()
        previewBroadcastTask = nil
        isLocalDragLocked = false
        isRemoteDragLocked = false
        webSocketTask?.cancel(with: .goingAway, reason: nil)
        webSocketTask = nil
        urlSession?.invalidateAndCancel()
        urlSession = nil
        connectionState = .disconnected
    }

    private func runConnectionLoop() async {
        var attempt = 0
        while isShouldStayConnected && !Task.isCancelled {
            if attempt == 0 {
                connectionState = .connecting
            }
            let session = URLSession(configuration: .default)
            let task = session.webSocketTask(with: wsURL)
            self.urlSession = session
            self.webSocketTask = task
            task.resume()

            var receivedAnyMessage = false
            do {
                if mockCapabilitiesEnabled {
                    try await sendOverWebSocket(.setMockMode(enabled: true))
                }
                while isShouldStayConnected && !Task.isCancelled {
                    let wsMessage = try await task.receive()
                    if !receivedAnyMessage {
                        receivedAnyMessage = true
                        attempt = 0
                        connectionState = .connected
                    }
                    let data: Data
                    switch wsMessage {
                    case .string(let text):
                        data = Data(text.utf8)
                    case .data(let raw):
                        data = raw
                    @unknown default:
                        continue
                    }
                    let decoded = try decoder.decode(ServerMessage.self, from: data)
                    await handleServerMessage(decoded)
                }
            } catch {
                if !isShouldStayConnected || Task.isCancelled {
                    break
                }
                attempt += 1
                connectionState = .reconnecting(attempt: attempt, reason: error.localizedDescription)
            }

            task.cancel(with: .goingAway, reason: nil)
            session.invalidateAndCancel()
            self.webSocketTask = nil
            self.urlSession = nil

            guard isShouldStayConnected && !Task.isCancelled else { break }
            let delaySeconds = min(0.5 * pow(1.6, Double(max(0, attempt - 1))), 3.0)
            try? await Task.sleep(for: .seconds(delaySeconds))
        }
    }

    // MARK: - Outgoing Messages

    public func invokeAction(_ action: String, args: [RuntimeValue] = []) {
        sendClientMessage(.invokeAction(action: action, args: args))
    }

    public func invokeEvent(_ event: String, sourceId: String) {
        sendClientMessage(.invokeEvent(event: event, sourceId: sourceId))
    }

    public func setState(name: String, value: RuntimeValue) {
        sendClientMessage(.setState(name: name, value: value))
    }

    public func undo() {
        guard canUndo else { return }
        cancelPendingDebouncedCommits()
        cancelPendingPreviewBroadcast()
        setDragLock(false)
        sendClientMessage(.undo)
    }

    public func redo() {
        guard canRedo else { return }
        cancelPendingDebouncedCommits()
        cancelPendingPreviewBroadcast()
        setDragLock(false)
        sendClientMessage(.redo)
    }

    public func invokeVariantAction(variantId: String, action: String, args: [RuntimeValue] = []) {
        sendClientMessage(.invokeVariantAction(variantId: variantId, action: action, args: args))
    }

    public func setVariantState(variantId: String, name: String, value: RuntimeValue) {
        sendClientMessage(.setVariantState(variantId: variantId, name: name, value: value))
    }

    public func adoptVariant(variantId: String) {
        sendClientMessage(.adoptVariant(variantId: variantId))
    }

    public func dismissVariants() {
        sendClientMessage(.dismissVariants)
    }

    public func togglePinnedEditMode() {
        #if !os(iOS)
        isPinnedEditMode.toggle()
        #endif
    }

    public func toggleInspectorPresentation() {
        inspectorPresentation = inspectorPresentation == .popover ? .sidePanel : .popover
    }

    public func selectNode(_ nodeID: String?, property: String? = nil, aiRequest: String? = nil) {
        #if os(iOS)
        _ = (nodeID, property, aiRequest)
        self.selectedNodeID = nil
        self.selectedProperty = nil
        self.aiRequestNote = ""
        #else
        self.selectedNodeID = nodeID
        self.selectedProperty = property
        if let aiRequest {
            self.aiRequestNote = aiRequest
        } else if nodeID == nil {
            self.aiRequestNote = ""
        }
        sendClientMessage(.selectNode(nodeId: nodeID, property: property, aiRequest: aiRequest))
        #endif
    }

    public func sendAIRequest(nodeID: String, property: String?, note: String) {
        let trimmed = note.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        self.selectedNodeID = nodeID
        self.selectedProperty = property
        self.aiRequestNote = trimmed
        sendClientMessage(.selectNode(nodeId: nodeID, property: property, aiRequest: trimmed))
        showToast("AIへ依頼を送信しました")
    }

    public func resolveEditableNodeId(_ nodeID: String) -> String {
        snapshot?.tree.findNode(id: nodeID)?.editableNodeId ?? nodeID
    }

    private func normalizingRewriteOp(_ op: RewriteOp) -> RewriteOp {
        switch op {
        case .setNodePropLiteral(let nodeId, let prop, let value):
            return .setNodePropLiteral(nodeId: resolveEditableNodeId(nodeId), prop: prop, value: value)
        case .setNodePropToken(let nodeId, let prop, let tokenRef):
            return .setNodePropToken(nodeId: resolveEditableNodeId(nodeId), prop: prop, tokenRef: tokenRef)
        case .setNodePropIcon(let nodeId, let prop, let iconRef):
            return .setNodePropIcon(nodeId: resolveEditableNodeId(nodeId), prop: prop, iconRef: iconRef)
        case .removeNodeProp(let nodeId, let prop):
            return .removeNodeProp(nodeId: resolveEditableNodeId(nodeId), prop: prop)
        case .toggleStackAxis(let nodeId):
            return .toggleStackAxis(nodeId: resolveEditableNodeId(nodeId))
        case .moveNode(let nodeId, let targetParentId, let index):
            return .moveNode(
                nodeId: resolveEditableNodeId(nodeId),
                targetParentId: resolveEditableNodeId(targetParentId),
                index: index
            )
        case .updateColorToken, .updateNumberToken, .replaceScreen:
            return op
        }
    }

    public func commitEdit(ops: [RewriteOp]) {
        guard !ops.isEmpty else { return }
        cancelPendingPreviewBroadcast()
        sendClientMessage(.commitEdit(ops: ops.map(normalizingRewriteOp)))
    }

    public func toggleStackAxis(nodeID: String) {
        commitEdit(ops: [.toggleStackAxis(nodeId: nodeID)])
    }

    public func moveNode(nodeID: String, targetParentID: String, index: Int) {
        commitEdit(ops: [.moveNode(nodeId: nodeID, targetParentId: targetParentID, index: index)])
    }

    public func setDragLock(_ active: Bool) {
        guard isLocalDragLocked != active else { return }
        isLocalDragLocked = active
        if !active {
            cancelPendingPreviewBroadcast()
        }
        sendClientMessage(.setDragLock(active: active))
    }

    public var currentLocalPreviewOverlay: RefinelPreviewOverlay {
        RefinelPreviewOverlay(
            nodeOverrides: liveNodeOverrides,
            colorTokenOverrides: liveColorTokenOverrides,
            numberTokenOverrides: liveNumberTokenOverrides
        )
    }

    public func broadcastPreviewPatchNow() {
        cancelPendingPreviewBroadcast()
        lastPreviewBroadcastDate = Date()
        sendClientMessage(.previewPatch(currentLocalPreviewOverlay))
    }

    public func scheduleThrottledPreviewPatch(intervalMilliseconds: Int = 16) {
        let interval = Double(max(1, intervalMilliseconds)) / 1000.0
        let elapsed = Date().timeIntervalSince(lastPreviewBroadcastDate)
        if elapsed >= interval && previewBroadcastTask == nil {
            lastPreviewBroadcastDate = Date()
            sendClientMessage(.previewPatch(currentLocalPreviewOverlay))
            return
        }
        guard previewBroadcastTask == nil else { return }
        let remainingMs = max(1, Int(((interval - elapsed) * 1000.0).rounded(.up)))
        previewBroadcastTask = Task { @MainActor [weak self] in
            try? await Task.sleep(for: .milliseconds(remainingMs))
            guard !Task.isCancelled, let self else { return }
            self.previewBroadcastTask = nil
            guard !self.currentLocalPreviewOverlay.isEmpty else { return }
            self.lastPreviewBroadcastDate = Date()
            self.sendClientMessage(.previewPatch(self.currentLocalPreviewOverlay))
        }
    }

    public func clearPreviewBroadcast() {
        cancelPendingPreviewBroadcast()
        sendClientMessage(.clearPreview)
    }

    public func cancelPendingPreviewBroadcast() {
        previewBroadcastTask?.cancel()
        previewBroadcastTask = nil
    }

    public func scheduleDebouncedCommit(
        key: String,
        delayMilliseconds: Int = 320,
        releaseDragLockAfterCommit: Bool = false,
        ops: [RewriteOp]
    ) {
        debouncedCommitTasks[key]?.cancel()
        debouncedCommitTasks[key] = Task { @MainActor [weak self] in
            try? await Task.sleep(for: .milliseconds(delayMilliseconds))
            guard !Task.isCancelled, let self else { return }
            self.debouncedCommitTasks.removeValue(forKey: key)
            self.commitEdit(ops: ops)
            if releaseDragLockAfterCommit {
                self.setDragLock(false)
            }
        }
    }

    public func cancelDebouncedCommit(key: String) {
        debouncedCommitTasks.removeValue(forKey: key)?.cancel()
    }

    public func cancelPendingDebouncedCommits() {
        for (_, task) in debouncedCommitTasks {
            task.cancel()
        }
        debouncedCommitTasks.removeAll()
    }

    private func sendClientMessage(_ message: ClientMessage) {
        if let handler = outgoingMessageHandler {
            Task { @MainActor in
                await handler(message)
            }
            return
        }
        Task { @MainActor [weak self] in
            do {
                try await self?.sendOverWebSocket(message)
            } catch {
                self?.lastErrorMessage = error.localizedDescription
            }
        }
    }

    private func sendOverWebSocket(_ message: ClientMessage) async throws {
        guard let webSocketTask else { return }
        let data = try encoder.encode(message)
        guard let text = String(data: data, encoding: .utf8) else { return }
        try await webSocketTask.send(.string(text))
    }

    // MARK: - Incoming Server Messages

    public func handleServerMessage(_ message: ServerMessage) async {
        switch message {
        case .snapshot(let incomingSnapshot, let source, let canUndo, let canRedo):
            self.snapshot = incomingSnapshot
            self.animationReplayTokens = [:]
            self.sourceCode = source
            self.canUndo = canUndo
            self.canRedo = canRedo
            self.connectionState = .connected
            clearAllLiveOverrides()
            #if !os(iOS)
            if let pendingID = pendingUITestSelectNodeID {
                pendingUITestSelectNodeID = nil
                if incomingSnapshot.tree.findNode(id: pendingID) != nil {
                    selectNode(pendingID)
                }
            }
            if let currentID = selectedNodeID, incomingSnapshot.tree.findNode(id: currentID) == nil {
                selectedNodeID = nil
                selectedProperty = nil
            }
            #else
            selectedNodeID = nil
            selectedProperty = nil
            #endif

        case .diff(let diff, let canUndo, let canRedo):
            self.canUndo = canUndo
            self.canRedo = canRedo
            for nodeID in diff.animations {
                animationReplayTokens[nodeID, default: 0] += 1
            }
            if let current = snapshot {
                let updated = current.applyingDiff(diff)
                self.snapshot = updated
                if let currentID = selectedNodeID, updated.tree.findNode(id: currentID) == nil {
                    selectedNodeID = nil
                    selectedProperty = nil
                }
            }
            if !diff.nodePatches.isEmpty || diff.tokensChanged || diff.fullTree != nil {
                clearAllLiveOverrides()
            }

        case .variants(let active, let variants, let canUndo, let canRedo):
            #if os(iOS)
            _ = (active, variants)
            self.variantsActive = false
            self.variants = []
            #else
            self.variantsActive = active && !variants.isEmpty
            self.variants = active ? variants : []
            #endif
            self.canUndo = canUndo
            self.canRedo = canRedo

        case .capabilityRequest(let requestId, let capability, let args):
            await executeCapabilityRequest(requestId: requestId, capability: capability, args: args)

        case .editAck(let ok, _, let error):
            clearAllLiveOverrides()
            if ok {
                lastErrorMessage = nil
                #if !os(iOS)
                showToast("保存しました")
                #endif
            } else {
                let msg = error ?? "更新に失敗しました"
                lastErrorMessage = msg
                #if !os(iOS)
                showToast(msg)
                #endif
            }

        case .error(let message):
            lastErrorMessage = message
            #if !os(iOS)
            showToast(message)
            #endif

        case .previewPatch(let overlay):
            self.remotePreviewOverrides = overlay

        case .clearPreview:
            self.remotePreviewOverrides = RefinelPreviewOverlay()

        case .selectionSync(let selection):
            #if os(iOS)
            _ = selection
            self.selectedNodeID = nil
            self.selectedProperty = nil
            self.aiRequestNote = ""
            #else
            if let selection {
                if snapshot == nil || snapshot?.tree.findNode(id: selection.nodeId) != nil {
                    self.selectedNodeID = selection.nodeId
                    self.selectedProperty = selection.property
                    if let note = selection.aiRequest {
                        self.aiRequestNote = note
                    }
                }
            } else {
                self.selectedNodeID = nil
                self.selectedProperty = nil
                self.aiRequestNote = ""
            }
            #endif

        case .dragLockState(let active):
            self.isRemoteDragLocked = active
        }
    }

    public func animationReplayToken(for node: RenderNode) -> Int {
        animationReplayTokens[node.sourceId ?? node.id] ?? 0
    }

    public func hasAnimationTrigger(event: String, sourceId: String) -> Bool {
        guard let root = snapshot?.tree else { return false }
        let expected = "\(event)/\(sourceId)"
        return Self.nodeHasAnimationTrigger(
            root,
            expected: expected,
            effectiveProps: { [self] node in effectiveProps(for: node) }
        )
    }

    private static func nodeHasAnimationTrigger(
        _ node: RenderNode,
        expected: String,
        effectiveProps: (RenderNode) -> [String: ResolvedPropValue]
    ) -> Bool {
        if case .keyword(let value)? = effectiveProps(node)["animate-on"], value == expected {
            return true
        }
        return node.children.contains { child in
            nodeHasAnimationTrigger(child, expected: expected, effectiveProps: effectiveProps)
        }
    }

    private func executeCapabilityRequest(requestId: String, capability: String, args: [RuntimeValue]) async {
        do {
            let executor: any RefinelCapabilityExecutor = mockCapabilitiesEnabled ? mockClipboard : realCapabilityExecutor
            let value = try await executor.execute(capability: capability, args: args)
            sendClientMessage(.capabilityResult(requestId: requestId, ok: true, value: value, error: nil))
            #if !os(iOS)
            if capability == "clipboard/copy", let copied = args.first?.stringValue {
                showToast("コピー: \(copied)")
            }
            #endif
        } catch {
            sendClientMessage(.capabilityResult(
                requestId: requestId,
                ok: false,
                value: nil,
                error: error.localizedDescription
            ))
            lastErrorMessage = error.localizedDescription
        }
    }

    // MARK: - 60fps Live Override Helpers

    public func setLiveNodePropOverride(
        nodeID: String,
        prop: String,
        value: ResolvedPropValue,
        broadcast: Bool = false
    ) {
        var props = liveNodeOverrides[nodeID] ?? [:]
        props[prop] = value
        liveNodeOverrides[nodeID] = props
        if broadcast {
            scheduleThrottledPreviewPatch()
        }
    }

    public func setLiveColorTokenOverride(
        name: String,
        light: String,
        dark: String,
        broadcast: Bool = false
    ) {
        liveColorTokenOverrides[name] = RefinelColorPair(light: light, dark: dark)
        if broadcast {
            scheduleThrottledPreviewPatch()
        }
    }

    public func setLiveNumberTokenOverride(
        category: TokenCategory,
        name: String,
        value: Double,
        broadcast: Bool = false
    ) {
        liveNumberTokenOverrides[numberTokenKey(category: category, name: name)] = value
        if broadcast {
            scheduleThrottledPreviewPatch()
        }
    }

    public func clearAllLiveOverrides() {
        cancelPendingPreviewBroadcast()
        liveNodeOverrides.removeAll()
        liveColorTokenOverrides.removeAll()
        liveNumberTokenOverrides.removeAll()
        remotePreviewOverrides = RefinelPreviewOverlay()
    }

    public func numberTokenKey(category: TokenCategory, name: String) -> String {
        "\(category.rawValue)/\(name)"
    }

    private func remoteColorTokenOverride(named name: String) -> RefinelColorPair? {
        remotePreviewOverrides.colorTokenOverrides[name]
            ?? remotePreviewOverrides.colorTokenOverrides[":color/\(name)"]
            ?? remotePreviewOverrides.colorTokenOverrides["color/\(name)"]
    }

    private func remoteNumberTokenOverride(category: TokenCategory, name: String) -> Double? {
        let key = numberTokenKey(category: category, name: name)
        return remotePreviewOverrides.numberTokenOverrides[key]
            ?? remotePreviewOverrides.numberTokenOverrides[":\(key)"]
    }

    public func effectiveColorToken(named name: String) -> RefinelColorPair? {
        if let override = liveColorTokenOverrides[name] {
            return override
        }
        if let remote = remoteColorTokenOverride(named: name) {
            return remote
        }
        if let token = snapshot?.tokens.color(named: name) {
            return RefinelColorPair(light: token.light, dark: token.dark)
        }
        return nil
    }

    public func effectiveNumberToken(category: TokenCategory, name: String) -> Double? {
        let key = numberTokenKey(category: category, name: name)
        if let override = liveNumberTokenOverrides[key] {
            return override
        }
        if let remote = remoteNumberTokenOverride(category: category, name: name) {
            return remote
        }
        switch category {
        case .space:
            return snapshot?.tokens.space(named: name)?.value
        case .radius:
            return snapshot?.tokens.radius(named: name)?.value
        case .color:
            return nil
        }
    }

    /// Resolves a node property taking 60fps local and remote preview overrides into account without mutating runtime state.
    public func effectiveValue(for nodeID: String, prop: ResolvedProp) -> ResolvedPropValue {
        let editableID = resolveEditableNodeId(nodeID)
        if let nodeOverride = liveNodeOverrides[nodeID]?[prop.name] {
            return nodeOverride
        }
        if editableID != nodeID, let templateOverride = liveNodeOverrides[editableID]?[prop.name] {
            return templateOverride
        }
        if let remoteOverride = remotePreviewOverrides.nodeOverrides[nodeID]?[prop.name] {
            return remoteOverride
        }
        if editableID != nodeID, let remoteTemplateOverride = remotePreviewOverrides.nodeOverrides[editableID]?[prop.name] {
            return remoteTemplateOverride
        }
        if case .token(_, let category, let tokenName) = prop.provenance {
            if category == "color", let colorOverride = liveColorTokenOverrides[tokenName] ?? remoteColorTokenOverride(named: tokenName) {
                return .color(light: colorOverride.light, dark: colorOverride.dark)
            }
            if category == "space", let val = liveNumberTokenOverrides["space/\(tokenName)"] ?? remoteNumberTokenOverride(category: .space, name: tokenName) {
                return .number(value: val)
            }
            if category == "radius", let val = liveNumberTokenOverrides["radius/\(tokenName)"] ?? remoteNumberTokenOverride(category: .radius, name: tokenName) {
                return .number(value: val)
            }
        }
        return prop.value
    }

    /// Returns effective props for a render node, including 60fps local and remote preview overrides.
    public func effectiveProps(for node: RenderNode) -> [String: ResolvedPropValue] {
        var result: [String: ResolvedPropValue] = [:]
        for prop in node.props {
            result[prop.name] = effectiveValue(for: node.id, prop: prop)
        }
        if let sourceId = node.sourceId, sourceId != node.id {
            if let remoteOverrides = remotePreviewOverrides.nodeOverrides[sourceId] {
                for (name, value) in remoteOverrides
                where liveNodeOverrides[sourceId]?[name] == nil && liveNodeOverrides[node.id]?[name] == nil {
                    result[name] = value
                }
            }
            if let overrides = liveNodeOverrides[sourceId] {
                for (name, value) in overrides where liveNodeOverrides[node.id]?[name] == nil {
                    result[name] = value
                }
            }
        }
        if let remoteOverrides = remotePreviewOverrides.nodeOverrides[node.id] {
            for (name, value) in remoteOverrides where liveNodeOverrides[node.id]?[name] == nil {
                result[name] = value
            }
        }
        if let overrides = liveNodeOverrides[node.id] {
            for (name, value) in overrides {
                result[name] = value
            }
        }
        return result
    }

    public var selectedNode: RenderNode? {
        guard let selectedNodeID else { return nil }
        return snapshot?.tree.findNode(id: selectedNodeID)
    }

    public func showToast(_ message: String) {
        lastWritebackToast = message
        toastClearTask?.cancel()
        toastClearTask = Task { @MainActor [weak self] in
            try? await Task.sleep(for: .seconds(2.8))
            guard !Task.isCancelled else { return }
            self?.lastWritebackToast = nil
        }
    }
}
