import SwiftUI

#if canImport(AppKit)
import AppKit
#endif

/// Root run-only live preview view embedded into a SwiftUI app on macOS and iOS.
/// Connects to `refinel-server` over WebSocket and renders live 60fps `PreviewPatch` updates
/// without any desktop editing UI or always-visible HUD overlays.
public struct RefinelDevRootView: View {
    @State private var client: RefinelDevClient
    @State private var lastSentViewport: CGSize = .zero

    public init(wsURL: URL = URL(string: "ws://127.0.0.1:4190/ws")!) {
        _client = State(initialValue: RefinelDevClient(wsURL: wsURL))
    }

    public init(client: RefinelDevClient) {
        _client = State(initialValue: client)
    }

    public var body: some View {
        runtimeWorkspace
            #if !os(iOS)
            .preferredColorScheme(client.colorSchemeOverride.preferredColorScheme)
            #endif
            #if os(macOS)
            .background {
                RefinelMacWindowConfigurator(
                    colorSchemeOverride: client.colorSchemeOverride,
                    disableWindowRestoration: client.isUITestMode
                )
                .frame(width: 0, height: 0)
                .allowsHitTesting(false)
            }
            #endif
            .onAppear {
                client.connect()
            }
            .onDisappear {
                client.disconnect()
            }
    }

    private var runtimeWorkspace: some View {
        GeometryReader { proxy in
            ZStack {
                if let snapshot = client.snapshot {
                    RefinelNodeRenderer(
                        node: snapshot.tree,
                        client: client,
                        isRoot: true,
                        applyRootSafeArea: false
                    )
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                } else {
                    connectingPlaceholder
                        .transition(.opacity)
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .onAppear {
                reportViewportIfChanged(proxy.size)
            }
            .onChange(of: proxy.size) { _, newSize in
                reportViewportIfChanged(newSize)
            }
            .onChange(of: client.connectionState) { _, newState in
                if newState == .connected {
                    lastSentViewport = .zero
                    reportViewportIfChanged(proxy.size)
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .overlay(alignment: .top) {
            if client.snapshot != nil, client.connectionState != .connected {
                connectionStatusPill
                    .padding(.top, 12)
                    .transition(.opacity)
            }
        }
        .animation(.easeInOut(duration: 0.2), value: client.connectionState.isConnected)
        .modifier(
            RefinelIgnoresSafeAreaModifier(
                edges: client.snapshot.flatMap { snapshot in
                    RefinelRendererHelpers.resolveIgnoresSafeAreaEdges(
                        client.effectiveProps(for: snapshot.tree)["ignores-safe-area"]
                    )
                }
            )
        )
    }

    private func reportViewportIfChanged(_ size: CGSize) {
        let w = Double(size.width.rounded())
        let h = Double(size.height.rounded())
        guard w > 0, h > 0 else { return }
        let rounded = CGSize(width: w, height: h)
        guard rounded != lastSentViewport else { return }
        lastSentViewport = rounded
        client.setViewport(width: w, height: h)
    }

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

    private var connectionStatusPill: some View {
        HStack(spacing: 6) {
            Circle()
                .fill(connectionDotColor)
                .frame(width: 7, height: 7)
            Text(client.connectionState.label)
                .font(.caption.weight(.medium))
                .foregroundStyle(.primary)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 6)
        .background(.ultraThinMaterial, in: Capsule())
        .shadow(color: Color.black.opacity(0.08), radius: 8, y: 2)
        .allowsHitTesting(false)
    }

    private var connectionDotColor: Color {
        switch client.connectionState {
        case .connected: return .green
        case .connecting, .reconnecting: return .orange
        case .disconnected: return .red
        }
    }
}

#if os(macOS)
private struct RefinelMacWindowConfigurator: NSViewRepresentable {
    let colorSchemeOverride: RefinelColorSchemePreference
    let disableWindowRestoration: Bool

    @MainActor
    final class Coordinator {
        weak var observedWindow: NSWindow?
        var desiredColorScheme: RefinelColorSchemePreference = .system
        var disableWindowRestoration: Bool = false

        func applyWindowState(to window: NSWindow) {
            if disableWindowRestoration {
                if window.isRestorable {
                    window.isRestorable = false
                }
                if observedWindow !== window {
                    window.setContentSize(NSSize(width: 920, height: 620))
                }
            }
            observedWindow = window
            applyAppearance(to: window)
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
    }

    func makeCoordinator() -> Coordinator {
        Coordinator()
    }

    func makeNSView(context: Context) -> NSView {
        let view = WindowObservingNSView()
        let coordinator = context.coordinator
        coordinator.desiredColorScheme = colorSchemeOverride
        coordinator.disableWindowRestoration = disableWindowRestoration
        view.onAttachToWindow = { window in
            coordinator.applyWindowState(to: window)
        }
        return view
    }

    func updateNSView(_ nsView: NSView, context: Context) {
        let coordinator = context.coordinator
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
