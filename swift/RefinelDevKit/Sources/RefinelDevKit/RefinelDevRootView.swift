import SwiftUI

#if canImport(AppKit)
import AppKit
#endif

/// Menu-bar Undo / Redo commands wired to `RefinelDevClient` while preserving native `TextField` editing undo.
public struct RefinelUndoCommands: Commands {
    public let client: RefinelDevClient

    public init(client: RefinelDevClient) {
        self.client = client
    }

    public var body: some Commands {
        CommandGroup(replacing: .undoRedo) {
            Button("元に戻す") {
                performUndo()
            }
            .keyboardShortcut("z", modifiers: .command)
            .disabled(!canPerformUndo)

            Button("やり直す") {
                performRedo()
            }
            .keyboardShortcut("z", modifiers: [.command, .shift])
            .disabled(!canPerformRedo)
        }
    }

    @MainActor
    private var canPerformUndo: Bool {
        client.canUndo || client.isNativeTextEditingActive
    }

    @MainActor
    private var canPerformRedo: Bool {
        client.canRedo || client.isNativeTextEditingActive
    }

    @MainActor
    private func performUndo() {
        #if canImport(AppKit)
        if let textView = NSApp.keyWindow?.firstResponder as? NSTextView,
           let undoManager = textView.undoManager,
           undoManager.canUndo {
            undoManager.undo()
            return
        }
        #endif
        client.undo()
    }

    @MainActor
    private func performRedo() {
        #if canImport(AppKit)
        if let textView = NSApp.keyWindow?.firstResponder as? NSTextView,
           let undoManager = textView.undoManager,
           undoManager.canRedo {
            undoManager.redo()
            return
        }
        #endif
        client.redo()
    }
}

/// Menu-bar Edit Mode toggle command (`Cmd+E`) pinned independently of momentary Option-key editing.
public struct RefinelEditModeCommands: Commands {
    public let client: RefinelDevClient

    public init(client: RefinelDevClient) {
        self.client = client
    }

    public var body: some Commands {
        CommandGroup(after: .undoRedo) {
            Toggle("編集モード", isOn: editModeBinding)
                .keyboardShortcut("e", modifiers: .command)
        }
    }

    @MainActor
    private var editModeBinding: Binding<Bool> {
        Binding(
            get: { client.isPinnedEditMode },
            set: { client.isPinnedEditMode = $0 }
        )
    }
}

/// Unified Refinel developer commands bundling Undo / Redo (`Cmd+Z`, `Cmd+Shift+Z`) and Edit Mode (`Cmd+E`).
public struct RefinelDevCommands: Commands {
    public let client: RefinelDevClient

    public init(client: RefinelDevClient) {
        self.client = client
    }

    public var body: some Commands {
        RefinelUndoCommands(client: client)
        RefinelEditModeCommands(client: client)
    }
}

/// Root developer-mode SwiftUI view embedded into the developer's app.
/// Preserves exact app canvas width across Run Mode, Edit Mode, Popover, outward-expanding Side Panel, and iOS Sheet.
public struct RefinelDevRootView: View {
    @State private var client: RefinelDevClient
    @State private var nodeFrames: [String: CGRect] = [:]

    #if os(macOS)
    @State private var macKeyMonitor = RefinelMacKeyMonitor()
    @State private var popoverCommittedOffset: CGSize = .zero
    @State private var popoverActiveDrag: CGSize = .zero
    @State private var isDraggingPopover: Bool = false
    @State private var wasPopoverVisible: Bool = false
    @State private var lastKnownPopoverOrigin: CGPoint = .zero
    #endif

    public init(wsURL: URL = URL(string: "ws://127.0.0.1:4190/ws")!) {
        _client = State(initialValue: RefinelDevClient(wsURL: wsURL))
    }

    public init(client: RefinelDevClient) {
        _client = State(initialValue: client)
    }

    private var isComparingVariants: Bool {
        client.variantsActive && !client.variants.isEmpty
    }

    private var isInspectorVisible: Bool {
        !isComparingVariants && client.selectedNodeID != nil
    }

    #if os(macOS)
    private var isSidePanelVisible: Bool {
        isInspectorVisible && client.inspectorPresentation == .sidePanel
    }

    private var isPopoverVisible: Bool {
        isInspectorVisible && client.inspectorPresentation == .popover
    }

    private var sidePanelExtraWidth: CGFloat {
        isSidePanelVisible ? RefinelPopoverLayout.defaultWidth : 0
    }
    #endif

    #if os(iOS)
    private var isIOSSheetPresented: Binding<Bool> {
        Binding(
            get: { isInspectorVisible },
            set: { presented in
                if !presented && client.selectedNodeID != nil {
                    client.selectNode(nil)
                }
            }
        )
    }
    #endif

    public var body: some View {
        platformRoot
            .preferredColorScheme(client.colorSchemeOverride.preferredColorScheme)
            .onAppear {
                client.connect()
                #if os(macOS)
                macKeyMonitor.start(client: client)
                #endif
            }
            .onDisappear {
                #if os(macOS)
                macKeyMonitor.stop(client: client)
                #endif
                client.disconnect()
            }
            #if os(macOS)
            .onChange(of: client.selectedNodeID) { _, _ in
                resetPopoverDrag()
            }
            .onReceive(NotificationCenter.default.publisher(for: NSApplication.didResignActiveNotification)) { _ in
                client.isOptionKeyHeld = false
            }
            .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
                client.isOptionKeyHeld = NSEvent.modifierFlags.contains(.option)
            }
            .onReceive(NotificationCenter.default.publisher(for: NSText.didBeginEditingNotification)) { _ in
                client.isNativeTextEditingActive = true
            }
            .onReceive(NotificationCenter.default.publisher(for: NSText.didEndEditingNotification)) { _ in
                client.isNativeTextEditingActive = false
            }
            #endif
    }

    @ViewBuilder
    private var platformRoot: some View {
        #if os(macOS)
        HStack(spacing: 0) {
            canvasWorkspace
                .frame(maxWidth: .infinity, maxHeight: .infinity)

            if isSidePanelVisible {
                RefinelInspectorPanel(
                    client: client,
                    chromeStyle: .sidePanel,
                    onTogglePresentation: {
                        resetPopoverDrag()
                        client.inspectorPresentation = .popover
                    },
                    onClose: {
                        client.selectNode(nil)
                    }
                )
                .frame(width: RefinelPopoverLayout.defaultWidth)
                .shadow(color: Color.black.opacity(0.06), radius: 4, x: -1, y: 0)
                .shadow(color: Color.black.opacity(0.11), radius: 18, x: -4, y: 0)
            }
        }
        .background {
            RefinelMacWindowResizer(
                targetExtraWidth: sidePanelExtraWidth,
                colorSchemeOverride: client.colorSchemeOverride,
                disableWindowRestoration: client.isUITestMode
            )
                .frame(width: 0, height: 0)
                .allowsHitTesting(false)
        }
        #elseif os(iOS)
        canvasWorkspace
            .sheet(isPresented: isIOSSheetPresented) {
                RefinelInspectorPanel(
                    client: client,
                    chromeStyle: .sheet,
                    onClose: {
                        client.selectNode(nil)
                    }
                )
                .presentationDetents([.medium, .large])
                .presentationDragIndicator(.visible)
                .presentationBackgroundInteraction(.enabled(upThrough: .medium))
            }
        #else
        canvasWorkspace
        #endif
    }

    private var canvasWorkspace: some View {
        GeometryReader { canvasProxy in
            #if os(macOS)
            let activePopoverState = computePopoverState(canvasSize: canvasProxy.size)
            let effectivePopoverOrigin = activePopoverState?.placement.origin ?? lastKnownPopoverOrigin
            #endif

            ZStack {
                if isComparingVariants {
                    RefinelComparisonView(client: client)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                        .transition(RefinelMotion.comparisonTransition)
                } else if let snapshot = client.snapshot {
                    RefinelNodeRenderer(node: snapshot.tree, client: client, isRoot: true)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                        .transition(RefinelMotion.comparisonTransition)
                } else {
                    connectingPlaceholder
                        .transition(.opacity)
                }
            }
            .animation(RefinelMotion.comparisonSpring, value: isComparingVariants)
            .frame(width: canvasProxy.size.width, height: canvasProxy.size.height)
            .onPreferenceChange(RefinelNodeFramePreferenceKey.self) { frames in
                if nodeFrames != frames {
                    nodeFrames = frames
                }
            }
            #if os(macOS)
            .overlay(alignment: .topTrailing) {
                macFloatingHUD
                    .padding(.top, 12)
                    .padding(.trailing, 12)
            }
            .overlay(alignment: .topLeading) {
                ZStack(alignment: .topLeading) {
                    if let state = activePopoverState {
                        floatingPopoverPanel(
                            selectedNodeID: state.nodeID,
                            placement: state.placement,
                            canvasSize: canvasProxy.size
                        )
                        .transition(RefinelMotion.popoverTransition)
                    }
                }
                .animation(RefinelMotion.popoverPresentationSpring, value: isPopoverVisible)
                .offset(x: effectivePopoverOrigin.x, y: effectivePopoverOrigin.y)
                .animation(
                    (isDraggingPopover || !wasPopoverVisible) ? nil : RefinelMotion.popoverAnchorSpring,
                    value: effectivePopoverOrigin
                )
            }
            .onChange(of: isPopoverVisible) { _, visible in
                if visible {
                    if let origin = activePopoverState?.placement.origin {
                        lastKnownPopoverOrigin = origin
                    }
                    Task { @MainActor in
                        if isPopoverVisible {
                            wasPopoverVisible = true
                        }
                    }
                } else {
                    wasPopoverVisible = false
                }
            }
            .onChange(of: activePopoverState?.placement.origin) { _, newOrigin in
                if let newOrigin {
                    lastKnownPopoverOrigin = newOrigin
                }
            }
            #elseif os(iOS)
            .overlay(alignment: .topTrailing) {
                iosUtilityHUD
                    .padding(.top, 8)
                    .padding(.trailing, 14)
            }
            .overlay(alignment: .bottomTrailing) {
                iosModeEdgeSwitch
                    .padding(.trailing, 14)
                    .padding(.bottom, 14)
            }
            #endif
            .overlay(alignment: .bottom) {
                ZStack {
                    if let toast = client.lastWritebackToast {
                        toastView(message: toast)
                            .padding(.bottom, 16)
                            .transition(RefinelMotion.toastTransition)
                    }
                }
                .animation(RefinelMotion.toastSpring, value: client.lastWritebackToast)
            }
            .coordinateSpace(name: RefinelCanvasCoordinateSpace.name)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    #if os(macOS)
    private struct ActivePopoverState {
        let nodeID: String
        let popSize: CGSize
        let placement: RefinelPopoverPlacement
    }

    private func computePopoverState(canvasSize: CGSize) -> ActivePopoverState? {
        guard isPopoverVisible, let selectedID = client.selectedNodeID else { return nil }
        let topSafeMargin: CGFloat = 54
        let popSize = RefinelPopoverLayout.popoverSize(
            canvasSize: canvasSize,
            preferredWidth: RefinelPopoverLayout.defaultWidth,
            maxHeight: RefinelPopoverLayout.defaultMaxHeight,
            margin: RefinelPopoverLayout.defaultMargin,
            topMargin: topSafeMargin
        )
        let totalDrag = CGSize(
            width: popoverCommittedOffset.width + popoverActiveDrag.width,
            height: popoverCommittedOffset.height + popoverActiveDrag.height
        )
        let placement = RefinelPopoverLayout.placement(
            anchorFrame: nodeFrames[selectedID],
            canvasSize: canvasSize,
            popoverSize: popSize,
            dragOffset: totalDrag,
            spacing: RefinelPopoverLayout.defaultSpacing,
            margin: RefinelPopoverLayout.defaultMargin,
            topMargin: topSafeMargin
        )
        return ActivePopoverState(nodeID: selectedID, popSize: popSize, placement: placement)
    }

    @ViewBuilder
    private func floatingPopoverPanel(
        selectedNodeID: String,
        placement: RefinelPopoverPlacement,
        canvasSize: CGSize
    ) -> some View {
        let topSafeMargin: CGFloat = 54

        RefinelInspectorPanel(
            client: client,
            chromeStyle: .popover,
            onTogglePresentation: {
                resetPopoverDrag()
                client.inspectorPresentation = .sidePanel
            },
            onClose: {
                client.selectNode(nil)
            },
            onDragChanged: { translation in
                isDraggingPopover = true
                popoverActiveDrag = translation
            },
            onDragEnded: { translation in
                let endDrag = CGSize(
                    width: popoverCommittedOffset.width + translation.width,
                    height: popoverCommittedOffset.height + translation.height
                )
                let finalPlacement = RefinelPopoverLayout.placement(
                    anchorFrame: nodeFrames[selectedNodeID],
                    canvasSize: canvasSize,
                    popoverSize: placement.size,
                    dragOffset: endDrag,
                    spacing: RefinelPopoverLayout.defaultSpacing,
                    margin: RefinelPopoverLayout.defaultMargin,
                    topMargin: topSafeMargin
                )
                popoverCommittedOffset = finalPlacement.clampedDragOffset
                popoverActiveDrag = .zero
                Task { @MainActor in
                    isDraggingPopover = false
                }
            }
        )
        .frame(width: placement.size.width, height: placement.size.height)
    }

    private func resetPopoverDrag() {
        popoverCommittedOffset = .zero
        popoverActiveDrag = .zero
        isDraggingPopover = false
    }
    #endif

    private var connectingPlaceholder: some View {
        VStack(spacing: 12) {
            ProgressView()
                .controlSize(.regular)
            Text(client.connectionState.label)
                .font(.subheadline.weight(.medium))
                .foregroundStyle(.secondary)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    // MARK: - Floating HUD Controls

    private enum RefinelInteractionMode: Hashable, Sendable {
        case run
        case edit
    }

    #if os(macOS)
    private var macFloatingHUD: some View {
        HStack(spacing: 8) {
            connectionDot

            if isComparingVariants {
                dismissComparisonButton
                    .transition(.scale(scale: 0.92).combined(with: .opacity))
            } else {
                modeToggle
                    .transition(.scale(scale: 0.92).combined(with: .opacity))
                if client.isOptionKeyHeld {
                    optionKeyBadge
                        .transition(.scale(scale: 0.88).combined(with: .opacity))
                }
            }

            undoRedoGroup
            appearanceIconButton
            mockCapabilityIconButton
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 6)
        .background(.ultraThinMaterial, in: Capsule())
        .shadow(color: Color.black.opacity(0.06), radius: 2, y: 1)
        .shadow(color: Color.black.opacity(0.12), radius: 14, y: 4)
        .animation(RefinelMotion.segmentedSpring, value: client.isOptionKeyHeld)
        .animation(RefinelMotion.segmentedSpring, value: isComparingVariants)
    }

    private var optionKeyBadge: some View {
        HStack(spacing: 4) {
            Circle()
                .fill(Color.accentColor)
                .frame(width: 6, height: 6)
            Text("⌥")
                .font(.caption.weight(.semibold))
                .foregroundStyle(.primary)
        }
        .padding(.horizontal, 7)
        .padding(.vertical, 4)
        .background(Color.primary.opacity(0.07), in: Capsule())
        .help("Optionキーで一時編集中")
    }
    #endif

    #if os(iOS)
    private var iosUtilityHUD: some View {
        HStack(spacing: 6) {
            undoRedoGroup
            appearanceIconButton
            mockCapabilityIconButton
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 5)
        .background(.ultraThinMaterial, in: Capsule())
        .shadow(color: Color.black.opacity(0.06), radius: 2, y: 1)
        .shadow(color: Color.black.opacity(0.12), radius: 14, y: 4)
    }

    private var iosModeEdgeSwitch: some View {
        HStack(spacing: 8) {
            connectionDot
            if isComparingVariants {
                dismissComparisonButton
                    .transition(.scale(scale: 0.92).combined(with: .opacity))
            } else {
                modeToggle
                    .transition(.scale(scale: 0.92).combined(with: .opacity))
            }
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 6)
        .background(.ultraThinMaterial, in: Capsule())
        .shadow(color: Color.black.opacity(0.07), radius: 2, y: 1)
        .shadow(color: Color.black.opacity(0.14), radius: 14, y: 4)
        .animation(RefinelMotion.segmentedSpring, value: isComparingVariants)
        .background {
            Button("編集モード") {
                client.togglePinnedEditMode()
            }
            .keyboardShortcut("e", modifiers: .command)
            .opacity(0)
            .allowsHitTesting(false)
            .accessibilityHidden(true)
        }
    }
    #endif

    private var connectionDot: some View {
        Circle()
            .fill(connectionDotColor)
            .frame(width: 8, height: 8)
            .padding(.leading, 2)
            .animation(.easeInOut(duration: 0.25), value: client.connectionState)
            .help(client.connectionState.label)
    }

    private var modeToggle: some View {
        RefinelSegmentedControl(
            options: [
                RefinelSegmentedOption(value: RefinelInteractionMode.run, title: "操作"),
                RefinelSegmentedOption(value: RefinelInteractionMode.edit, title: "編集")
            ],
            selection: client.isEditMode ? .edit : .run,
            style: .capsule,
            fontSize: 12,
            horizontalPadding: 11,
            verticalPadding: 4,
            expandsEqually: false
        ) { mode in
            client.isPinnedEditMode = (mode == .edit)
        }
    }

    private var dismissComparisonButton: some View {
        Button {
            client.dismissVariants()
        } label: {
            Text("比較を閉じる")
                .font(.caption.weight(.semibold))
                .foregroundStyle(.primary)
                .padding(.horizontal, 11)
                .padding(.vertical, 5)
                .background(Color.primary.opacity(0.08), in: Capsule())
        }
        .buttonStyle(RefinelSpringButtonStyle(shape: Capsule()))
    }

    private var undoRedoGroup: some View {
        HStack(spacing: 4) {
            undoButton
            redoButton
        }
    }

    @ViewBuilder
    private var undoButton: some View {
        let button = Button {
            client.undo()
        } label: {
            Image(systemName: "arrow.uturn.backward")
                .font(.system(size: 11, weight: .semibold))
                .foregroundStyle(client.canUndo ? AnyShapeStyle(.primary) : AnyShapeStyle(.tertiary))
                .frame(width: 24, height: 24)
                .background(
                    Color.primary.opacity(client.canUndo ? 0.07 : 0.03),
                    in: Circle()
                )
        }
        .buttonStyle(RefinelSpringButtonStyle(shape: Circle()))
        .disabled(!client.canUndo)
        .animation(RefinelMotion.hoverTransition, value: client.canUndo)
        .help("元に戻す")

        #if os(iOS)
        button.keyboardShortcut("z", modifiers: .command)
        #else
        button
        #endif
    }

    @ViewBuilder
    private var redoButton: some View {
        let button = Button {
            client.redo()
        } label: {
            Image(systemName: "arrow.uturn.forward")
                .font(.system(size: 11, weight: .semibold))
                .foregroundStyle(client.canRedo ? AnyShapeStyle(.primary) : AnyShapeStyle(.tertiary))
                .frame(width: 24, height: 24)
                .background(
                    Color.primary.opacity(client.canRedo ? 0.07 : 0.03),
                    in: Circle()
                )
        }
        .buttonStyle(RefinelSpringButtonStyle(shape: Circle()))
        .disabled(!client.canRedo)
        .animation(RefinelMotion.hoverTransition, value: client.canRedo)
        .help("やり直す")

        #if os(iOS)
        button.keyboardShortcut("z", modifiers: [.command, .shift])
        #else
        button
        #endif
    }

    private var appearanceIconButton: some View {
        Button {
            withAnimation(RefinelMotion.selectionSnappy) {
                client.colorSchemeOverride = client.colorSchemeOverride.next
            }
        } label: {
            Image(systemName: client.colorSchemeOverride.symbolName)
                .font(.system(size: 11, weight: .semibold))
                .foregroundStyle(.primary)
                .contentTransition(.symbolEffect(.replace))
                .frame(width: 24, height: 24)
                .background(Color.primary.opacity(0.07), in: Circle())
        }
        .buttonStyle(RefinelSpringButtonStyle(shape: Circle()))
        .help(client.colorSchemeOverride.helpLabel)
    }

    private var mockCapabilityIconButton: some View {
        Button {
            withAnimation(RefinelMotion.selectionSnappy) {
                client.mockCapabilitiesEnabled.toggle()
            }
        } label: {
            Image(systemName: client.mockCapabilitiesEnabled ? "shippingbox.fill" : "shippingbox")
                .font(.system(size: 11, weight: .semibold))
                .foregroundStyle(client.mockCapabilitiesEnabled ? .white : .primary)
                .contentTransition(.symbolEffect(.replace))
                .frame(width: 24, height: 24)
                .background(
                    client.mockCapabilitiesEnabled ? Color.accentColor : Color.primary.opacity(0.07),
                    in: Circle()
                )
        }
        .buttonStyle(RefinelSpringButtonStyle(shape: Circle(), isAccent: client.mockCapabilitiesEnabled))
        .animation(RefinelMotion.selectionSnappy, value: client.mockCapabilitiesEnabled)
        .help(client.mockCapabilitiesEnabled ? "モック有効" : "OS機能を使用")
    }

    private var connectionDotColor: Color {
        switch client.connectionState {
        case .connected: return .green
        case .connecting, .reconnecting: return .orange
        case .disconnected: return .red
        }
    }

    private func toastView(message: String) -> some View {
        HStack(spacing: 7) {
            Circle()
                .fill(Color.green)
                .frame(width: 7, height: 7)
            Text(message)
                .font(.caption.weight(.medium))
                .foregroundStyle(.primary)
                .contentTransition(.opacity)
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 8)
        .background(.ultraThinMaterial, in: Capsule())
        .shadow(color: Color.black.opacity(0.07), radius: 2, y: 1)
        .shadow(color: Color.black.opacity(0.14), radius: 12, y: 4)
    }
}

// MARK: - macOS Option-Key Monitor & Outward Window Resizer

#if os(macOS)
@MainActor
private final class RefinelMacKeyMonitor {
    private var monitorToken: Any?

    func start(client: RefinelDevClient) {
        guard monitorToken == nil else { return }
        client.isOptionKeyHeld = NSEvent.modifierFlags.contains(.option)
        monitorToken = NSEvent.addLocalMonitorForEvents(matching: [.flagsChanged, .keyDown]) { [weak client] event in
            guard let client else { return event }
            let isFlagsChanged = event.type == .flagsChanged
            let isOptionPressed = event.modifierFlags.contains(.option)
            let isPlainEscape = event.type == .keyDown
                && event.keyCode == 53
                && event.modifierFlags.intersection([.command, .control, .option]).isEmpty
            let shouldConsume = MainActor.assumeIsolated {
                if isFlagsChanged {
                    client.isOptionKeyHeld = isOptionPressed
                    return false
                }
                if isPlainEscape,
                   client.selectedNodeID != nil,
                   !(NSApp.keyWindow?.firstResponder is NSTextView) {
                    client.selectNode(nil)
                    return true
                }
                return false
            }
            return shouldConsume ? nil : event
        }
    }

    func stop(client: RefinelDevClient) {
        if let token = monitorToken {
            NSEvent.removeMonitor(token)
            monitorToken = nil
        }
        client.isOptionKeyHeld = false
    }
}

private struct RefinelMacWindowResizer: NSViewRepresentable {
    let targetExtraWidth: CGFloat
    let colorSchemeOverride: RefinelColorSchemePreference
    let disableWindowRestoration: Bool

    @MainActor
    final class Coordinator {
        weak var observedWindow: NSWindow?
        var appliedExtraWidth: CGFloat = 0
        var desiredExtraWidth: CGFloat = 0
        var desiredColorScheme: RefinelColorSchemePreference = .system
        var disableWindowRestoration: Bool = false

        func applyWindowState(to window: NSWindow) {
            if disableWindowRestoration {
                if window.isRestorable {
                    window.isRestorable = false
                }
                if observedWindow !== window {
                    // Start from deterministic base canvas size in automated UI test mode
                    window.setContentSize(NSSize(width: 920, height: 620))
                }
            }
            applyAppearance(to: window)
            applyDesiredWidth(to: window)
        }

        func applyAppearance(to window: NSWindow) {
            switch desiredColorScheme {
            case .system:
                if window.appearance != nil {
                    window.appearance = nil
                }
            case .light:
                if window.appearance?.name != .aqua {
                    window.appearance = NSAppearance(named: .aqua)
                }
            case .dark:
                if window.appearance?.name != .darkAqua {
                    window.appearance = NSAppearance(named: .darkAqua)
                }
            }
        }

        func applyDesiredWidth(to window: NSWindow) {
            if observedWindow !== window {
                observedWindow = window
                appliedExtraWidth = 0
            }

            if window.styleMask.contains(.fullScreen) {
                appliedExtraWidth = 0
                return
            }

            let delta = desiredExtraWidth - appliedExtraWidth
            guard abs(delta) > 0.5 else { return }

            var frame = window.frame
            let beforeWidth = frame.size.width
            let nextWidth = max(window.minSize.width, beforeWidth + delta)

            if delta > 0, let visibleFrame = window.screen?.visibleFrame {
                let overflowRight = (frame.origin.x + nextWidth) - visibleFrame.maxX
                if overflowRight > 0 {
                    frame.origin.x = max(visibleFrame.minX, frame.origin.x - overflowRight)
                }
            }

            frame.size.width = nextWidth
            window.setFrame(frame, display: true, animate: false)
            let actualAppliedDelta = window.frame.size.width - beforeWidth
            appliedExtraWidth = desiredExtraWidth == 0
                ? 0
                : max(0, appliedExtraWidth + actualAppliedDelta)
        }

        func restoreIfNeeded() {
            guard let window = observedWindow, abs(appliedExtraWidth) > 0.5 else { return }
            desiredExtraWidth = 0
            applyDesiredWidth(to: window)
        }
    }

    func makeCoordinator() -> Coordinator {
        Coordinator()
    }

    func makeNSView(context: Context) -> NSView {
        let view = WindowObservingNSView()
        let coordinator = context.coordinator
        coordinator.desiredExtraWidth = targetExtraWidth
        coordinator.desiredColorScheme = colorSchemeOverride
        coordinator.disableWindowRestoration = disableWindowRestoration
        view.onAttachToWindow = { window in
            coordinator.applyWindowState(to: window)
        }
        return view
    }

    func updateNSView(_ nsView: NSView, context: Context) {
        let coordinator = context.coordinator
        coordinator.desiredExtraWidth = targetExtraWidth
        coordinator.desiredColorScheme = colorSchemeOverride
        coordinator.disableWindowRestoration = disableWindowRestoration
        if let observingView = nsView as? WindowObservingNSView {
            observingView.onAttachToWindow = { window in
                coordinator.applyWindowState(to: window)
            }
        }
        if let window = nsView.window {
            Task { @MainActor in
                coordinator.applyWindowState(to: window)
            }
        }
    }

    static func dismantleNSView(_ nsView: NSView, coordinator: Coordinator) {
        coordinator.restoreIfNeeded()
    }
}

private final class WindowObservingNSView: NSView {
    var onAttachToWindow: ((NSWindow) -> Void)?

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if let window {
            onAttachToWindow?(window)
        }
    }
}
#endif
