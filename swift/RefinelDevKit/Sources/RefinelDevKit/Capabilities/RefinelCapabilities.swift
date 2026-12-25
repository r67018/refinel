import Foundation

#if canImport(AppKit)
import AppKit
#elseif canImport(UIKit)
import UIKit
#endif

public enum RefinelCapabilityError: Error, LocalizedError, Sendable, Equatable {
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

public protocol RefinelCapabilityExecutor: Sendable {
    func supports(capability: String) -> Bool
    @MainActor
    func execute(capability: String, args: [RuntimeValue]) async throws -> RuntimeValue
}

/// Real OS clipboard binding (`NSPasteboard` on macOS, `UIPasteboard` on iOS).
public struct ClipboardCapability: RefinelCapabilityExecutor, Sendable {
    public init() {}

    public func supports(capability: String) -> Bool {
        capability == "clipboard/copy"
    }

    @MainActor
    public func execute(capability: String, args: [RuntimeValue]) async throws -> RuntimeValue {
        guard capability == "clipboard/copy" else {
            throw RefinelCapabilityError.unsupportedCapability(capability)
        }
        guard let first = args.first, let text = first.stringValue else {
            throw RefinelCapabilityError.invalidArguments("clipboard/copy expects 1 string argument")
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
public final class MockClipboardCapability: RefinelCapabilityExecutor {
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
            throw RefinelCapabilityError.unsupportedCapability(capability)
        }
        guard let first = args.first, let text = first.stringValue else {
            throw RefinelCapabilityError.invalidArguments("clipboard/copy expects 1 string argument")
        }
        copiedTexts.append(text)
        return .unit
    }
}

/// Checks whether an external URL uses an allowed scheme (`http`, `https`, `mailto`, `tel`).
public func isAllowedExternalURL(_ raw: String) -> Bool {
    let lower = raw.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
    return lower.hasPrefix("http://")
        || lower.hasPrefix("https://")
        || lower.hasPrefix("mailto:")
        || lower.hasPrefix("tel:")
}

/// Real OS key-value storage binding backed by `UserDefaults.standard`.
public struct StorageCapability: RefinelCapabilityExecutor, Sendable {
    public init() {}

    public func supports(capability: String) -> Bool {
        capability == "storage/get" || capability == "storage/set" || capability == "storage/remove"
    }

    @MainActor
    public func execute(capability: String, args: [RuntimeValue]) async throws -> RuntimeValue {
        switch capability {
        case "storage/get":
            guard let key = args.first?.stringValue else {
                throw RefinelCapabilityError.invalidArguments("storage/get expects 1 string argument")
            }
            if let value = UserDefaults.standard.string(forKey: key) {
                return .option(.string(value))
            }
            return .option(nil)
        case "storage/set":
            guard args.count >= 2, let key = args[0].stringValue, let value = args[1].stringValue else {
                throw RefinelCapabilityError.invalidArguments("storage/set expects 2 string arguments")
            }
            UserDefaults.standard.set(value, forKey: key)
            return .unit
        case "storage/remove":
            guard let key = args.first?.stringValue else {
                throw RefinelCapabilityError.invalidArguments("storage/remove expects 1 string argument")
            }
            UserDefaults.standard.removeObject(forKey: key)
            return .unit
        default:
            throw RefinelCapabilityError.unsupportedCapability(capability)
        }
    }
}

/// Real OS URL opener (`NSWorkspace` on macOS, `UIApplication` on iOS) with scheme validation.
public struct URLOpenCapability: RefinelCapabilityExecutor, Sendable {
    public init() {}

    public func supports(capability: String) -> Bool {
        capability == "url/open"
    }

    @MainActor
    public func execute(capability: String, args: [RuntimeValue]) async throws -> RuntimeValue {
        guard capability == "url/open" else {
            throw RefinelCapabilityError.unsupportedCapability(capability)
        }
        guard let raw = args.first?.stringValue else {
            throw RefinelCapabilityError.invalidArguments("url/open expects 1 string argument")
        }
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard isAllowedExternalURL(trimmed), let url = URL(string: trimmed) else {
            return .bool(false)
        }
        #if os(macOS)
        return .bool(NSWorkspace.shared.open(url))
        #elseif canImport(UIKit)
        let opened = await UIApplication.shared.open(url)
        return .bool(opened)
        #else
        return .bool(false)
        #endif
    }
}

/// In-memory mock key-value storage capability for isolated unit tests.
@MainActor
public final class MockStorageCapability: RefinelCapabilityExecutor {
    public private(set) var values: [String: String] = [:]

    public nonisolated init() {}

    public nonisolated func supports(capability: String) -> Bool {
        capability == "storage/get" || capability == "storage/set" || capability == "storage/remove"
    }

    public func execute(capability: String, args: [RuntimeValue]) async throws -> RuntimeValue {
        switch capability {
        case "storage/get":
            guard let key = args.first?.stringValue else {
                throw RefinelCapabilityError.invalidArguments("storage/get expects 1 string argument")
            }
            return .option(values[key].map { .string($0) })
        case "storage/set":
            guard args.count >= 2, let key = args[0].stringValue, let value = args[1].stringValue else {
                throw RefinelCapabilityError.invalidArguments("storage/set expects 2 string arguments")
            }
            values[key] = value
            return .unit
        case "storage/remove":
            guard let key = args.first?.stringValue else {
                throw RefinelCapabilityError.invalidArguments("storage/remove expects 1 string argument")
            }
            values.removeValue(forKey: key)
            return .unit
        default:
            throw RefinelCapabilityError.unsupportedCapability(capability)
        }
    }
}

/// In-memory mock URL opener for isolated unit tests.
@MainActor
public final class MockURLOpenCapability: RefinelCapabilityExecutor {
    public private(set) var openedURLs: [String] = []

    public nonisolated init() {}

    public nonisolated func supports(capability: String) -> Bool {
        capability == "url/open"
    }

    public func execute(capability: String, args: [RuntimeValue]) async throws -> RuntimeValue {
        guard capability == "url/open" else {
            throw RefinelCapabilityError.unsupportedCapability(capability)
        }
        guard let raw = args.first?.stringValue else {
            throw RefinelCapabilityError.invalidArguments("url/open expects 1 string argument")
        }
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard isAllowedExternalURL(trimmed) else {
            return .bool(false)
        }
        openedURLs.append(trimmed)
        return .bool(true)
    }
}

/// Generates a lowercase RFC 4122 version 4 UUID string.
public struct DeviceUUIDCapability: RefinelCapabilityExecutor, Sendable {
    public init() {}

    public func supports(capability: String) -> Bool {
        capability == "device/uuid"
    }

    @MainActor
    public func execute(capability: String, args: [RuntimeValue]) async throws -> RuntimeValue {
        guard capability == "device/uuid" else {
            throw RefinelCapabilityError.unsupportedCapability(capability)
        }
        guard args.isEmpty else {
            throw RefinelCapabilityError.invalidArguments("device/uuid expects 0 arguments")
        }
        return .string(UUID().uuidString.lowercased())
    }
}

/// Returns the current Unix epoch timestamp in milliseconds as a float.
public struct ClockNowMsCapability: RefinelCapabilityExecutor, Sendable {
    public init() {}

    public func supports(capability: String) -> Bool {
        capability == "clock/now-ms"
    }

    @MainActor
    public func execute(capability: String, args: [RuntimeValue]) async throws -> RuntimeValue {
        guard capability == "clock/now-ms" else {
            throw RefinelCapabilityError.unsupportedCapability(capability)
        }
        guard args.isEmpty else {
            throw RefinelCapabilityError.invalidArguments("clock/now-ms expects 0 arguments")
        }
        return .float((Date().timeIntervalSince1970 * 1000.0).rounded(.towardZero))
    }
}

/// Deterministic mock UUID capability for isolated unit tests.
@MainActor
public final class MockDeviceUUIDCapability: RefinelCapabilityExecutor {
    public private(set) var generatedCount: Int = 0
    private let fixedUUID: String?

    public nonisolated init(fixedUUID: String? = nil) {
        self.fixedUUID = fixedUUID
    }

    public nonisolated func supports(capability: String) -> Bool {
        capability == "device/uuid"
    }

    public func execute(capability: String, args: [RuntimeValue]) async throws -> RuntimeValue {
        guard capability == "device/uuid" else {
            throw RefinelCapabilityError.unsupportedCapability(capability)
        }
        guard args.isEmpty else {
            throw RefinelCapabilityError.invalidArguments("device/uuid expects 0 arguments")
        }
        generatedCount += 1
        if let fixedUUID {
            return .string(fixedUUID.lowercased())
        }
        return .string(String(format: "00000000-0000-4000-8000-%012x", generatedCount))
    }
}

/// Deterministic mock clock capability for isolated unit tests.
@MainActor
public final class MockClockNowMsCapability: RefinelCapabilityExecutor {
    public var fixedNowMs: Double

    public nonisolated init(fixedNowMs: Double = 1_700_000_000_000.0) {
        self.fixedNowMs = fixedNowMs
    }

    public nonisolated func supports(capability: String) -> Bool {
        capability == "clock/now-ms"
    }

    public func execute(capability: String, args: [RuntimeValue]) async throws -> RuntimeValue {
        guard capability == "clock/now-ms" else {
            throw RefinelCapabilityError.unsupportedCapability(capability)
        }
        guard args.isEmpty else {
            throw RefinelCapabilityError.invalidArguments("clock/now-ms expects 0 arguments")
        }
        return .float(fixedNowMs)
    }
}

/// Composite executor dispatching to registered capability implementations.
public struct CompositeCapabilityExecutor: RefinelCapabilityExecutor, Sendable {
    private let executors: [any RefinelCapabilityExecutor]

    public init(executors: [any RefinelCapabilityExecutor]) {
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
        throw RefinelCapabilityError.unsupportedCapability(capability)
    }
}
