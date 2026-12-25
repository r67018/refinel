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

public typealias LiveColorPair = RefinelColorPair

@MainActor
@Observable
public final class RefinelDevClient {
    public let wsURL: URL
    public let realCapabilityExecutor: any RefinelCapabilityExecutor
    public let mockClipboard: MockClipboardCapability
    private let mockCapabilityExecutor: any RefinelCapabilityExecutor

    public private(set) var snapshot: RuntimeSnapshot?
    public private(set) var sourceCode: String = ""
    public private(set) var connectionState: RefinelConnectionState = .disconnected
    public private(set) var animationReplayTokens: [String: Int] = [:]
    public private(set) var cachedIfChildren: [String: RenderNode] = [:]

    public var colorSchemeOverride: RefinelColorSchemePreference = .system
    public var mockCapabilitiesEnabled: Bool = false {
        didSet {
            guard oldValue != mockCapabilitiesEnabled else { return }
            sendClientMessage(.setMockMode(enabled: mockCapabilitiesEnabled))
        }
    }

    public var lastErrorMessage: String?
    public private(set) var isUITestMode: Bool = false

    /// 60fps remote preview overrides streamed from GPUI Studio via `ServerMessage.previewPatch`.
    public var remotePreviewOverrides: RefinelPreviewOverlay = RefinelPreviewOverlay()

    /// Optional outgoing message hook used by tests or custom transports.
    public var outgoingMessageHandler: (@MainActor (ClientMessage) async -> Void)?

    private var urlSession: URLSession?
    private var webSocketTask: URLSessionWebSocketTask?
    private var connectionLoopTask: Task<Void, Never>?
    private var isShouldStayConnected: Bool = false
    private let encoder = JSONEncoder()
    private let decoder = JSONDecoder()

    public init(
        wsURL: URL = URL(string: "ws://127.0.0.1:4190/ws")!,
        realCapabilityExecutor: any RefinelCapabilityExecutor = CompositeCapabilityExecutor(
            executors: [
                ClipboardCapability(),
                StorageCapability(),
                URLOpenCapability(),
                DeviceUUIDCapability(),
                ClockNowMsCapability()
            ]
        ),
        mockClipboard: MockClipboardCapability = MockClipboardCapability()
    ) {
        self.wsURL = wsURL
        self.realCapabilityExecutor = realCapabilityExecutor
        self.mockClipboard = mockClipboard
        self.mockCapabilityExecutor = CompositeCapabilityExecutor(
            executors: [
                mockClipboard,
                MockStorageCapability(),
                MockURLOpenCapability(),
                MockDeviceUUIDCapability(),
                MockClockNowMsCapability()
            ]
        )
    }

    /// Applies opt-in UI test scenario environment variables when present.
    public func applyUITestEnvironment(_ environment: [String: String] = ProcessInfo.processInfo.environment) {
        if let rawScheme = environment["REFINEL_UI_TEST_SCHEME"]?
            .trimmingCharacters(in: .whitespacesAndNewlines)
            .lowercased(),
           !rawScheme.isEmpty {
            switch rawScheme {
            case "light":
                colorSchemeOverride = .light
                isUITestMode = true
            case "dark":
                colorSchemeOverride = .dark
                isUITestMode = true
            case "system", "auto":
                colorSchemeOverride = .system
                isUITestMode = true
            default:
                break
            }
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

    private var hoveredNodeIds: Set<String> = []
    private var pressedNodeIds: Set<String> = []
    private var focusedNodeId: String? = nil

    public func setState(name: String, value: RuntimeValue) {
        sendClientMessage(.setState(name: name, value: value))
    }

    public func setViewport(width: Double, height: Double) {
        guard width.isFinite, height.isFinite, width > 0, height > 0 else { return }
        sendClientMessage(.setViewport(width: width, height: height))
    }

    public func setNodeHovered(_ nodeID: String, active: Bool) {
        let changed: Bool
        if active {
            changed = hoveredNodeIds.insert(nodeID).inserted
        } else {
            changed = hoveredNodeIds.remove(nodeID) != nil
        }
        if changed {
            sendInteractionState()
        }
    }

    public func setNodePressed(_ nodeID: String, active: Bool) {
        let changed: Bool
        if active {
            changed = pressedNodeIds.insert(nodeID).inserted
        } else {
            changed = pressedNodeIds.remove(nodeID) != nil
        }
        if changed {
            sendInteractionState()
        }
    }

    public func setNodeFocused(_ nodeID: String, active: Bool) {
        let next: String? = active ? nodeID : (focusedNodeId == nodeID ? nil : focusedNodeId)
        if next != focusedNodeId {
            focusedNodeId = next
            sendInteractionState()
        }
    }

    private func sendInteractionState() {
        sendClientMessage(
            .setInteractionState(
                hovered: hoveredNodeIds.sorted(),
                pressed: pressedNodeIds.sorted(),
                focused: focusedNodeId
            )
        )
    }

    public func resolveEditableNodeId(_ nodeID: String) -> String {
        snapshot?.tree.findNode(id: nodeID)?.editableNodeId ?? nodeID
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
        case .snapshot(let incomingSnapshot, let source, _, _):
            self.snapshot = incomingSnapshot
            self.animationReplayTokens = [:]
            self.cachedIfChildren = [:]
            self.updateIfChildCache(from: incomingSnapshot.tree)
            self.sourceCode = source
            self.connectionState = .connected
            self.remotePreviewOverrides = RefinelPreviewOverlay()

        case .diff(let diff, _, _):
            for nodeID in diff.animations {
                animationReplayTokens[nodeID, default: 0] += 1
            }
            if let current = snapshot {
                let updated = current.applyingDiff(diff)
                self.snapshot = updated
                self.updateIfChildCache(from: updated.tree)
            }
            if !diff.nodePatches.isEmpty || diff.tokensChanged || diff.fullTree != nil {
                self.remotePreviewOverrides = RefinelPreviewOverlay()
            }

        case .capabilityRequest(let requestId, let capability, let args):
            await executeCapabilityRequest(requestId: requestId, capability: capability, args: args)

        case .editAck(let ok, _, let error):
            self.remotePreviewOverrides = RefinelPreviewOverlay()
            if ok {
                lastErrorMessage = nil
            } else {
                lastErrorMessage = error ?? "更新に失敗しました"
            }

        case .error(let message):
            lastErrorMessage = message

        case .previewPatch(let overlay):
            self.remotePreviewOverrides = overlay

        case .clearPreview:
            self.remotePreviewOverrides = RefinelPreviewOverlay()

        case .variants, .selectionSync, .dragLockState:
            break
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

    public func cachedIfChild(for nodeID: String) -> RenderNode? {
        cachedIfChildren[nodeID]
    }

    public func evictCachedIfChild(for nodeID: String) {
        cachedIfChildren.removeValue(forKey: nodeID)
    }

    private func updateIfChildCache(from root: RenderNode) {
        var presentIfIDs: Set<String> = []
        func walk(_ node: RenderNode) {
            if node.kind == "if" {
                presentIfIDs.insert(node.id)
                if node.activeBranch == true, let first = node.children.first {
                    cachedIfChildren[node.id] = first
                }
            }
            for child in node.children {
                walk(child)
            }
        }
        walk(root)
        for key in cachedIfChildren.keys where !presentIfIDs.contains(key) {
            cachedIfChildren.removeValue(forKey: key)
        }
    }

    private func executeCapabilityRequest(requestId: String, capability: String, args: [RuntimeValue]) async {
        do {
            let executor: any RefinelCapabilityExecutor = mockCapabilitiesEnabled ? mockCapabilityExecutor : realCapabilityExecutor
            let value = try await executor.execute(capability: capability, args: args)
            sendClientMessage(.capabilityResult(requestId: requestId, ok: true, value: value, error: nil))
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

    // MARK: - 60fps Remote Preview Resolution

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
        if let remote = remoteColorTokenOverride(named: name) {
            return remote
        }
        if let token = snapshot?.tokens.color(named: name) {
            return RefinelColorPair(light: token.light, dark: token.dark)
        }
        return nil
    }

    public func effectiveNumberToken(category: TokenCategory, name: String) -> Double? {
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

    /// Resolves a node property taking 60fps remote preview overrides into account without mutating runtime state.
    public func effectiveValue(for nodeID: String, prop: ResolvedProp) -> ResolvedPropValue {
        let editableID = resolveEditableNodeId(nodeID)
        if let remoteOverride = remotePreviewOverrides.nodeOverrides[nodeID]?[prop.name] {
            return remoteOverride
        }
        if editableID != nodeID, let remoteTemplateOverride = remotePreviewOverrides.nodeOverrides[editableID]?[prop.name] {
            return remoteTemplateOverride
        }
        if case .token(_, let category, let tokenName) = prop.provenance {
            if category == "color", let colorOverride = remoteColorTokenOverride(named: tokenName) {
                return .color(light: colorOverride.light, dark: colorOverride.dark)
            }
            if category == "space", let val = remoteNumberTokenOverride(category: .space, name: tokenName) {
                return .number(value: val)
            }
            if category == "radius", let val = remoteNumberTokenOverride(category: .radius, name: tokenName) {
                return .number(value: val)
            }
        }
        return prop.value
    }

    /// Returns effective props for a render node, including 60fps remote preview overrides.
    public func effectiveProps(for node: RenderNode) -> [String: ResolvedPropValue] {
        var result: [String: ResolvedPropValue] = [:]
        for prop in node.props {
            result[prop.name] = effectiveValue(for: node.id, prop: prop)
        }
        if let sourceId = node.sourceId, sourceId != node.id {
            if let remoteOverrides = remotePreviewOverrides.nodeOverrides[sourceId] {
                for (name, value) in remoteOverrides {
                    result[name] = value
                }
            }
        }
        if let remoteOverrides = remotePreviewOverrides.nodeOverrides[node.id] {
            for (name, value) in remoteOverrides {
                result[name] = value
            }
        }
        return result
    }
}
