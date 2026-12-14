import Foundation

#if canImport(AppKit)
import AppKit
#elseif canImport(UIKit)
import UIKit
#endif

public enum FixirCapabilityError: Error, LocalizedError, Sendable, Equatable {
    case unsupportedCapability(String)
    case invalidArguments(String)

    public var errorDescription: String? {
        switch self {
        case .unsupportedCapability(let name):
            return "Unsupported capability: \(name)"
        case .invalidArguments(let detail):
            return "Invalid capability arguments: \(detail)"
        }
    }
}

public protocol FixirCapabilityExecutor: Sendable {
    func supports(capability: String) -> Bool
    @MainActor
    func execute(capability: String, args: [RuntimeValue]) async throws -> RuntimeValue
}

/// Real OS clipboard binding (`NSPasteboard` on macOS, `UIPasteboard` on iOS).
public struct ClipboardCapability: FixirCapabilityExecutor, Sendable {
    public init() {}

    public func supports(capability: String) -> Bool {
        capability == "clipboard/copy"
    }

    @MainActor
    public func execute(capability: String, args: [RuntimeValue]) async throws -> RuntimeValue {
        guard capability == "clipboard/copy" else {
            throw FixirCapabilityError.unsupportedCapability(capability)
        }
        guard let first = args.first, let text = first.stringValue else {
            throw FixirCapabilityError.invalidArguments("clipboard/copy expects 1 string argument")
        }
        #if canImport(AppKit)
        let pasteboard = NSPasteboard.general
        pasteboard.clearContents()
        pasteboard.setString(text, forType: .string)
        #elseif canImport(UIKit)
        UIPasteboard.general.string = text
        #endif
        return .unit
    }
}

/// In-memory mock clipboard capability for isolated dev/test runs without mutating the OS pasteboard.
@MainActor
public final class MockClipboardCapability: FixirCapabilityExecutor {
    public private(set) var copiedTexts: [String] = []

    public nonisolated init() {}

    public var lastCopiedText: String? {
        copiedTexts.last
    }

    public func reset() {
        copiedTexts.removeAll()
    }

    public nonisolated func supports(capability: String) -> Bool {
        capability == "clipboard/copy"
    }

    public func execute(capability: String, args: [RuntimeValue]) async throws -> RuntimeValue {
        guard capability == "clipboard/copy" else {
            throw FixirCapabilityError.unsupportedCapability(capability)
        }
        guard let first = args.first, let text = first.stringValue else {
            throw FixirCapabilityError.invalidArguments("clipboard/copy expects 1 string argument")
        }
        copiedTexts.append(text)
        return .unit
    }
}

/// Composite executor dispatching to registered capability implementations.
public struct CompositeCapabilityExecutor: FixirCapabilityExecutor, Sendable {
    private let executors: [any FixirCapabilityExecutor]

    public init(executors: [any FixirCapabilityExecutor]) {
        self.executors = executors
    }

    public func supports(capability: String) -> Bool {
        executors.contains { $0.supports(capability: capability) }
    }

    @MainActor
    public func execute(capability: String, args: [RuntimeValue]) async throws -> RuntimeValue {
        for executor in executors where executor.supports(capability: capability) {
            return try await executor.execute(capability: capability, args: args)
        }
        throw FixirCapabilityError.unsupportedCapability(capability)
    }
}
