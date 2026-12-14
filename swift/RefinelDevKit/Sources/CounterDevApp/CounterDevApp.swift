import RefinelDevKit
import Foundation
import SwiftUI
#if canImport(AppKit)
import AppKit

final class MacAppDelegate: NSObject, NSApplicationDelegate {
    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApplication.shared.setActivationPolicy(.regular)
        NSApplication.shared.activate(ignoringOtherApps: true)
    }
}
#endif

@main
struct CounterDevApp: App {
    #if canImport(AppKit)
    @NSApplicationDelegateAdaptor(MacAppDelegate.self) private var appDelegate
    #endif

    @State private var client: RefinelDevClient

    init() {
        let wsURL = Self.resolveWebSocketURL()
        let client = RefinelDevClient(wsURL: wsURL)
        client.applyUITestEnvironment()
        _client = State(initialValue: client)
    }

    var body: some Scene {
        WindowGroup("Refinel Counter") {
            RefinelDevRootView(client: client)
        }
        #if os(macOS)
        .defaultSize(width: 920, height: 620)
        #endif
        .commands {
            RefinelDevCommands(client: client)
        }
    }

    private static func resolveWebSocketURL() -> URL {
        let defaultURL = URL(string: "ws://127.0.0.1:4190/ws")!
        let args = CommandLine.arguments

        for index in args.indices {
            let arg = args[index]
            if arg == "--ws-url", index + 1 < args.count {
                if let parsed = URL(string: args[index + 1]) {
                    return parsed
                }
            } else if arg.hasPrefix("--ws-url=") {
                let raw = String(arg.dropFirst("--ws-url=".count))
                if let parsed = URL(string: raw) {
                    return parsed
                }
            }
        }

        if let envValue = ProcessInfo.processInfo.environment["REFINEL_WS_URL"],
           let parsed = URL(string: envValue) {
            return parsed
        }

        return defaultURL
    }
}
