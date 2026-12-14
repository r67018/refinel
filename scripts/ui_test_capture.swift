import AppKit
import CoreGraphics
import Foundation
import ImageIO
import ScreenCaptureKit
import UniformTypeIdentifiers

struct CaptureArgs {
    var appName: String?
    var pid: Int32?
    var titleContains: String?
    var outPath: String?
}

func parseArgs() -> CaptureArgs {
    var parsed = CaptureArgs()
    let args = CommandLine.arguments
    var i = 1
    while i < args.count {
        switch args[i] {
        case "--app":
            if i + 1 < args.count {
                parsed.appName = args[i + 1]
                i += 2
            } else {
                i += 1
            }
        case "--pid":
            if i + 1 < args.count {
                parsed.pid = Int32(args[i + 1])
                i += 2
            } else {
                i += 1
            }
        case "--title":
            if i + 1 < args.count {
                parsed.titleContains = args[i + 1]
                i += 2
            } else {
                i += 1
            }
        case "--out":
            if i + 1 < args.count {
                parsed.outPath = args[i + 1]
                i += 2
            } else {
                i += 1
            }
        default:
            i += 1
        }
    }
    return parsed
}

func savePNG(image: CGImage, to url: URL) throws {
    let parent = url.deletingLastPathComponent()
    try FileManager.default.createDirectory(at: parent, withIntermediateDirectories: true)
    guard let dest = CGImageDestinationCreateWithURL(
        url as CFURL,
        UTType.png.identifier as CFString,
        1,
        nil
    ) else {
        throw NSError(
            domain: "ui_test_capture",
            code: 2,
            userInfo: [NSLocalizedDescriptionKey: "Failed to create PNG destination at \(url.path)"]
        )
    }
    CGImageDestinationAddImage(dest, image, nil)
    if !CGImageDestinationFinalize(dest) {
        throw NSError(
            domain: "ui_test_capture",
            code: 3,
            userInfo: [NSLocalizedDescriptionKey: "Failed to finalize PNG at \(url.path)"]
        )
    }
}

func backingScaleForWindow(_ frame: CGRect) -> CGFloat {
    let center = CGPoint(x: frame.midX, y: frame.midY)
    for screen in NSScreen.screens {
        if screen.frame.contains(center) {
            return max(screen.backingScaleFactor, 2.0)
        }
    }
    return max(NSScreen.main?.backingScaleFactor ?? 2.0, 2.0)
}

func runCapture(args: CaptureArgs) async throws {
    guard let outPath = args.outPath, !outPath.isEmpty else {
        fputs("usage: ui_test_capture.swift [--app <AppName>] [--pid <PID>] [--title <Title>] --out <path.png>\n", stderr)
        exit(2)
    }
    if args.appName == nil && args.pid == nil && args.titleContains == nil {
        fputs("error: specify at least one of --app, --pid, or --title\n", stderr)
        exit(2)
    }

    let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: false)

    let matching = content.windows.filter { win in
        guard win.frame.width >= 100, win.frame.height >= 100 else { return false }
        if let pid = args.pid {
            guard win.owningApplication?.processID == pid else { return false }
        }
        if let app = args.appName {
            let ownName = win.owningApplication?.applicationName ?? ""
            let bundleId = win.owningApplication?.bundleIdentifier ?? ""
            let title = win.title ?? ""
            let matches = ownName.localizedCaseInsensitiveContains(app)
                || bundleId.localizedCaseInsensitiveContains(app)
                || title.localizedCaseInsensitiveContains(app)
            if !matches { return false }
        }
        if let titleFilter = args.titleContains {
            let title = win.title ?? ""
            if !title.localizedCaseInsensitiveContains(titleFilter) {
                return false
            }
        }
        return true
    }

    // Prefer largest on-screen standard layer window (layer 0) matching criteria.
    let target = matching.sorted { a, b in
        let aLayer0 = a.windowLayer == 0
        let bLayer0 = b.windowLayer == 0
        if aLayer0 != bLayer0 { return aLayer0 }
        let aArea = a.frame.width * a.frame.height
        let bArea = b.frame.width * b.frame.height
        return aArea > bArea
    }.first

    guard let window = target else {
        fputs(
            "error: no matching window found (app=\(args.appName ?? "nil"), pid=\(args.pid.map(String.init) ?? "nil"), title=\(args.titleContains ?? "nil"))\n",
            stderr
        )
        exit(1)
    }

    let filter = SCContentFilter(desktopIndependentWindow: window)
    let scale = backingScaleForWindow(window.frame)
    let config = SCStreamConfiguration()
    config.width = Int((window.frame.width * scale).rounded())
    config.height = Int((window.frame.height * scale).rounded())
    config.scalesToFit = true
    config.showsCursor = false
    config.captureResolution = .best

    let image = try await SCScreenshotManager.captureImage(
        contentFilter: filter,
        configuration: config
    )
    let outURL = URL(fileURLWithPath: outPath)
    try savePNG(image: image, to: outURL)
    print("captured \(image.width)x\(image.height) -> \(outURL.path)")
}

// Initialize NSApplication on the main thread before invoking ScreenCaptureKit.
_ = NSApplication.shared
let parsedArgs = parseArgs()

Task {
    do {
        try await runCapture(args: parsedArgs)
        exit(0)
    } catch {
        fputs("error: \(error.localizedDescription)\n", stderr)
        exit(1)
    }
}

RunLoop.main.run()
