import Foundation
import SwiftUI

#if canImport(AppKit)
import AppKit
#elseif canImport(UIKit)
import UIKit
#endif

// MARK: - Runtime Values

public indirect enum RuntimeValue: Codable, Sendable, Equatable, Hashable {
    case int(Int64)
    case float(Double)
    case bool(Bool)
    case string(String)
    case unit
    case list([RuntimeValue])
    case record(typeName: String, fields: [String: RuntimeValue])
    case enumValue(enumName: String, variant: String, payload: RuntimeValue?)
    case option(RuntimeValue?)
    case result(ok: Bool, value: RuntimeValue)

    private enum CodingKeys: String, CodingKey {
        case type
        case value
    }

    private struct RecordPayload: Codable {
        let typeName: String
        let fields: [String: RuntimeValue]

        private enum CodingKeys: String, CodingKey {
            case typeName = "type_name"
            case fields
        }
    }

    private struct EnumPayload: Codable {
        let enumName: String
        let variant: String
        let payload: RuntimeValue?

        private enum CodingKeys: String, CodingKey {
            case enumName = "enum_name"
            case variant
            case payload
        }

        func encode(to encoder: Encoder) throws {
            var container = encoder.container(keyedBy: CodingKeys.self)
            try container.encode(enumName, forKey: .enumName)
            try container.encode(variant, forKey: .variant)
            if let payload {
                try container.encode(payload, forKey: .payload)
            }
        }
    }

    private struct ResultPayload: Codable {
        let ok: Bool
        let value: RuntimeValue
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        let type = try container.decode(String.self, forKey: .type)
        switch type {
        case "int":
            self = .int(try container.decode(Int64.self, forKey: .value))
        case "float":
            self = .float(try container.decode(Double.self, forKey: .value))
        case "bool":
            self = .bool(try container.decode(Bool.self, forKey: .value))
        case "string":
            self = .string(try container.decode(String.self, forKey: .value))
        case "unit":
            self = .unit
        case "list":
            self = .list(try container.decode([RuntimeValue].self, forKey: .value))
        case "record":
            let payload = try container.decode(RecordPayload.self, forKey: .value)
            self = .record(typeName: payload.typeName, fields: payload.fields)
        case "enum":
            let payload = try container.decode(EnumPayload.self, forKey: .value)
            self = .enumValue(
                enumName: payload.enumName,
                variant: payload.variant,
                payload: payload.payload
            )
        case "option":
            self = .option(try container.decodeIfPresent(RuntimeValue.self, forKey: .value))
        case "result":
            let payload = try container.decode(ResultPayload.self, forKey: .value)
            self = .result(ok: payload.ok, value: payload.value)
        default:
            throw DecodingError.dataCorruptedError(
                forKey: .type,
                in: container,
                debugDescription: "Unknown RuntimeValue type: \(type)"
            )
        }
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .int(let v):
            try container.encode("int", forKey: .type)
            try container.encode(v, forKey: .value)
        case .float(let v):
            try container.encode("float", forKey: .type)
            try container.encode(v, forKey: .value)
        case .bool(let v):
            try container.encode("bool", forKey: .type)
            try container.encode(v, forKey: .value)
        case .string(let v):
            try container.encode("string", forKey: .type)
            try container.encode(v, forKey: .value)
        case .unit:
            try container.encode("unit", forKey: .type)
        case .list(let items):
            try container.encode("list", forKey: .type)
            try container.encode(items, forKey: .value)
        case .record(let typeName, let fields):
            try container.encode("record", forKey: .type)
            try container.encode(RecordPayload(typeName: typeName, fields: fields), forKey: .value)
        case .enumValue(let enumName, let variant, let payload):
            try container.encode("enum", forKey: .type)
            try container.encode(
                EnumPayload(enumName: enumName, variant: variant, payload: payload),
                forKey: .value
            )
        case .option(let v):
            try container.encode("option", forKey: .type)
            if let v {
                try container.encode(v, forKey: .value)
            } else {
                try container.encodeNil(forKey: .value)
            }
        case .result(let ok, let value):
            try container.encode("result", forKey: .type)
            try container.encode(ResultPayload(ok: ok, value: value), forKey: .value)
        }
    }

    public var displayString: String {
        switch self {
        case .int(let v):
            return "\(v)"
        case .float(let v):
            return v.truncatingRemainder(dividingBy: 1) == 0 ? String(format: "%.0f", v) : String(format: "%.2f", v)
        case .bool(let v):
            return v ? "true" : "false"
        case .string(let v):
            return "\"\(v)\""
        case .unit:
            return "()"
        case .list(let items):
            return "[\(items.map(\.displayString).joined(separator: ", "))]"
        case .record(let typeName, let fields):
            let parts = fields.keys.sorted().compactMap { key in
                fields[key].map { "\(key): \($0.displayString)" }
            }
            return "\(typeName)(\(parts.joined(separator: ", ")))"
        case .enumValue(let enumName, let variant, let payload):
            if let payload {
                return "\(enumName)/\(variant)(\(payload.displayString))"
            }
            return "\(enumName)/\(variant)"
        case .option(let value):
            if let value {
                return "some(\(value.displayString))"
            }
            return "none"
        case .result(let ok, let value):
            return ok ? "ok(\(value.displayString))" : "err(\(value.displayString))"
        }
    }

    public var stringValue: String? {
        switch self {
        case .string(let s): return s
        case .int(let i): return "\(i)"
        case .float(let f): return "\(f)"
        case .bool(let b): return b ? "true" : "false"
        case .unit, .list, .record, .enumValue, .option, .result: return nil
        }
    }
}

// MARK: - Tokens

public enum TokenCategory: String, Codable, Sendable, Equatable, Hashable, CaseIterable {
    case color
    case space
    case radius
}

public struct ColorTokenSnapshot: Codable, Sendable, Equatable, Identifiable {
    public var id: String { name }
    public let name: String
    public let light: String
    public let dark: String

    public init(name: String, light: String, dark: String) {
        self.name = name
        self.light = light
        self.dark = dark
    }
}

public struct NumberTokenSnapshot: Codable, Sendable, Equatable, Identifiable {
    public var id: String { name }
    public let name: String
    public let value: Double

    public init(name: String, value: Double) {
        self.name = name
        self.value = value
    }
}

public struct RefinelColorPair: Codable, Sendable, Equatable, Hashable {
    public var light: String
    public var dark: String

    public init(light: String, dark: String) {
        self.light = light
        self.dark = dark
    }
}

public struct TokensSnapshot: Codable, Sendable, Equatable {
    public let colors: [ColorTokenSnapshot]
    public let spaces: [NumberTokenSnapshot]
    public let radii: [NumberTokenSnapshot]
    public let usageCounts: [String: Int]

    private enum CodingKeys: String, CodingKey {
        case colors
        case spaces
        case radii
        case usageCounts = "usage_counts"
    }

    public init(
        colors: [ColorTokenSnapshot] = [],
        spaces: [NumberTokenSnapshot] = [],
        radii: [NumberTokenSnapshot] = [],
        usageCounts: [String: Int] = [:]
    ) {
        self.colors = colors
        self.spaces = spaces
        self.radii = radii
        self.usageCounts = usageCounts
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        self.colors = try container.decodeIfPresent([ColorTokenSnapshot].self, forKey: .colors) ?? []
        self.spaces = try container.decodeIfPresent([NumberTokenSnapshot].self, forKey: .spaces) ?? []
        self.radii = try container.decodeIfPresent([NumberTokenSnapshot].self, forKey: .radii) ?? []
        self.usageCounts = try container.decodeIfPresent([String: Int].self, forKey: .usageCounts) ?? [:]
    }

    public func color(named name: String) -> ColorTokenSnapshot? {
        colors.first { $0.name == name }
    }

    public func space(named name: String) -> NumberTokenSnapshot? {
        spaces.first { $0.name == name }
    }

    public func radius(named name: String) -> NumberTokenSnapshot? {
        radii.first { $0.name == name }
    }

    public func usageCount(forTokenRef tokenRef: String, category: String? = nil, tokenName: String? = nil) -> Int? {
        if let exact = usageCounts[tokenRef] {
            return exact
        }
        if let category, let tokenName {
            if let canonical = usageCounts[":\(category)/\(tokenName)"] {
                return canonical
            }
            if let bare = usageCounts["\(category)/\(tokenName)"] {
                return bare
            }
        }
        return nil
    }
}

// MARK: - Resolved Props & Provenance

public struct ResolvedGradientStop: Codable, Sendable, Equatable {
    public let light: String
    public let dark: String
    public let position: Double

    public init(light: String, dark: String, position: Double) {
        self.light = light
        self.dark = dark
        self.position = position
    }
}

public struct ResolvedIconShape: Codable, Sendable, Equatable {
    public let d: String
    public let filled: Bool

    public init(d: String, filled: Bool = false) {
        self.d = d
        self.filled = filled
    }

    private enum CodingKeys: String, CodingKey {
        case d
        case filled
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        self.d = try container.decode(String.self, forKey: .d)
        self.filled = try container.decodeIfPresent(Bool.self, forKey: .filled) ?? false
    }
}

public enum ResolvedPropValue: Codable, Sendable, Equatable {
    case string(value: String)
    case stringList(values: [String])
    case number(value: Double)
    case percent(value: Double)
    case bool(value: Bool)
    case color(light: String, dark: String)
    case linearGradient(angle: Double, stops: [ResolvedGradientStop])
    case radialGradient(stops: [ResolvedGradientStop])
    case keyword(value: String)
    case action(name: String, args: [RuntimeValue] = [])
    case stateBind(stateName: String, value: String)
    case icon(name: String, shapes: [ResolvedIconShape] = [])
    case asset(name: String, path: String)

    private enum CodingKeys: String, CodingKey {
        case type
        case value
        case values
        case light
        case dark
        case angle
        case stops
        case name
        case shapes
        case path
        case args
        case stateName = "state_name"
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        let type = try container.decode(String.self, forKey: .type)
        switch type {
        case "string":
            self = .string(value: try container.decode(String.self, forKey: .value))
        case "string_list":
            self = .stringList(values: try container.decode([String].self, forKey: .values))
        case "number":
            self = .number(value: try container.decode(Double.self, forKey: .value))
        case "percent":
            self = .percent(value: try container.decode(Double.self, forKey: .value))
        case "bool":
            self = .bool(value: try container.decode(Bool.self, forKey: .value))
        case "color":
            self = .color(
                light: try container.decode(String.self, forKey: .light),
                dark: try container.decode(String.self, forKey: .dark)
            )
        case "linear_gradient":
            self = .linearGradient(
                angle: try container.decode(Double.self, forKey: .angle),
                stops: try container.decode([ResolvedGradientStop].self, forKey: .stops)
            )
        case "radial_gradient":
            self = .radialGradient(
                stops: try container.decode([ResolvedGradientStop].self, forKey: .stops)
            )
        case "keyword":
            self = .keyword(value: try container.decode(String.self, forKey: .value))
        case "action":
            self = .action(
                name: try container.decode(String.self, forKey: .name),
                args: try container.decodeIfPresent([RuntimeValue].self, forKey: .args) ?? []
            )
        case "state_bind":
            self = .stateBind(
                stateName: try container.decode(String.self, forKey: .stateName),
                value: try container.decode(String.self, forKey: .value)
            )
        case "icon":
            self = .icon(
                name: try container.decode(String.self, forKey: .name),
                shapes: try container.decodeIfPresent([ResolvedIconShape].self, forKey: .shapes) ?? []
            )
        case "asset":
            self = .asset(
                name: try container.decode(String.self, forKey: .name),
                path: try container.decode(String.self, forKey: .path)
            )
        default:
            throw DecodingError.dataCorruptedError(
                forKey: .type,
                in: container,
                debugDescription: "Unknown ResolvedPropValue type: \(type)"
            )
        }
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .string(let value):
            try container.encode("string", forKey: .type)
            try container.encode(value, forKey: .value)
        case .stringList(let values):
            try container.encode("string_list", forKey: .type)
            try container.encode(values, forKey: .values)
        case .number(let value):
            try container.encode("number", forKey: .type)
            try container.encode(value, forKey: .value)
        case .percent(let value):
            try container.encode("percent", forKey: .type)
            try container.encode(value, forKey: .value)
        case .bool(let value):
            try container.encode("bool", forKey: .type)
            try container.encode(value, forKey: .value)
        case .color(let light, let dark):
            try container.encode("color", forKey: .type)
            try container.encode(light, forKey: .light)
            try container.encode(dark, forKey: .dark)
        case .linearGradient(let angle, let stops):
            try container.encode("linear_gradient", forKey: .type)
            try container.encode(angle, forKey: .angle)
            try container.encode(stops, forKey: .stops)
        case .radialGradient(let stops):
            try container.encode("radial_gradient", forKey: .type)
            try container.encode(stops, forKey: .stops)
        case .keyword(let value):
            try container.encode("keyword", forKey: .type)
            try container.encode(value, forKey: .value)
        case .action(let name, let args):
            try container.encode("action", forKey: .type)
            try container.encode(name, forKey: .name)
            if !args.isEmpty {
                try container.encode(args, forKey: .args)
            }
        case .stateBind(let stateName, let value):
            try container.encode("state_bind", forKey: .type)
            try container.encode(stateName, forKey: .stateName)
            try container.encode(value, forKey: .value)
        case .icon(let name, let shapes):
            try container.encode("icon", forKey: .type)
            try container.encode(name, forKey: .name)
            if !shapes.isEmpty {
                try container.encode(shapes, forKey: .shapes)
            }
        case .asset(let name, let path):
            try container.encode("asset", forKey: .type)
            try container.encode(name, forKey: .name)
            try container.encode(path, forKey: .path)
        }
    }
}

public enum PropProvenance: Codable, Sendable, Equatable {
    case literal(source: String)
    case token(tokenRef: String, category: String, tokenName: String)
    case expression(source: String)

    private enum CodingKeys: String, CodingKey {
        case kind
        case source
        case tokenRef = "token_ref"
        case category
        case tokenName = "token_name"
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        let kind = try container.decode(String.self, forKey: .kind)
        switch kind {
        case "literal":
            self = .literal(source: try container.decode(String.self, forKey: .source))
        case "token":
            self = .token(
                tokenRef: try container.decode(String.self, forKey: .tokenRef),
                category: try container.decode(String.self, forKey: .category),
                tokenName: try container.decode(String.self, forKey: .tokenName)
            )
        case "expression":
            self = .expression(source: try container.decode(String.self, forKey: .source))
        default:
            throw DecodingError.dataCorruptedError(
                forKey: .kind,
                in: container,
                debugDescription: "Unknown PropProvenance kind: \(kind)"
            )
        }
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .literal(let source):
            try container.encode("literal", forKey: .kind)
            try container.encode(source, forKey: .source)
        case .token(let tokenRef, let category, let tokenName):
            try container.encode("token", forKey: .kind)
            try container.encode(tokenRef, forKey: .tokenRef)
            try container.encode(category, forKey: .category)
            try container.encode(tokenName, forKey: .tokenName)
        case .expression(let source):
            try container.encode("expression", forKey: .kind)
            try container.encode(source, forKey: .source)
        }
    }
}

public struct ResolvedProp: Codable, Sendable, Equatable, Identifiable {
    public var id: String { name }
    public let name: String
    public let value: ResolvedPropValue
    public let provenance: PropProvenance

    public init(name: String, value: ResolvedPropValue, provenance: PropProvenance) {
        self.name = name
        self.value = value
        self.provenance = provenance
    }
}

// MARK: - Render Tree & Snapshots

public struct RenderNode: Codable, Sendable, Equatable, Identifiable {
    public let id: String
    public let sourceId: String?
    public let kind: String
    public let props: [ResolvedProp]
    public let tracksHover: Bool
    public let tracksPress: Bool
    public let tracksFocus: Bool
    public let activeBranch: Bool?
    public let children: [RenderNode]

    public var editableNodeId: String {
        sourceId ?? id
    }

    private enum CodingKeys: String, CodingKey {
        case id
        case sourceId = "source_id"
        case kind
        case props
        case tracksHover = "tracks_hover"
        case tracksPress = "tracks_press"
        case tracksFocus = "tracks_focus"
        case activeBranch = "active_branch"
        case children
    }

    public init(
        id: String,
        kind: String,
        props: [ResolvedProp] = [],
        activeBranch: Bool? = nil,
        children: [RenderNode] = [],
        sourceId: String? = nil,
        tracksHover: Bool = false,
        tracksPress: Bool = false,
        tracksFocus: Bool = false
    ) {
        self.id = id
        self.sourceId = sourceId
        self.kind = kind
        self.props = props
        self.tracksHover = tracksHover
        self.tracksPress = tracksPress
        self.tracksFocus = tracksFocus
        self.activeBranch = activeBranch
        self.children = children
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        self.id = try container.decode(String.self, forKey: .id)
        self.sourceId = try container.decodeIfPresent(String.self, forKey: .sourceId)
        self.kind = try container.decode(String.self, forKey: .kind)
        self.props = try container.decode([ResolvedProp].self, forKey: .props)
        self.tracksHover = try container.decodeIfPresent(Bool.self, forKey: .tracksHover) ?? false
        self.tracksPress = try container.decodeIfPresent(Bool.self, forKey: .tracksPress) ?? false
        self.tracksFocus = try container.decodeIfPresent(Bool.self, forKey: .tracksFocus) ?? false
        self.activeBranch = try container.decodeIfPresent(Bool.self, forKey: .activeBranch)
        self.children = try container.decode([RenderNode].self, forKey: .children)
    }

    public func prop(named name: String) -> ResolvedProp? {
        props.first { $0.name == name }
    }

    public func findNode(id targetID: String) -> RenderNode? {
        if id == targetID {
            return self
        }
        for child in children {
            if let found = child.findNode(id: targetID) {
                return found
            }
        }
        return nil
    }

    public func applyingPatches(_ patches: [String: NodePatch]) -> RenderNode {
        let updatedProps: [ResolvedProp]
        let updatedActiveBranch: Bool?
        if let patch = patches[id] {
            updatedProps = patch.props
            updatedActiveBranch = patch.activeBranch ?? activeBranch
        } else {
            updatedProps = props
            updatedActiveBranch = activeBranch
        }
        return RenderNode(
            id: id,
            kind: kind,
            props: updatedProps,
            activeBranch: updatedActiveBranch,
            children: children.map { $0.applyingPatches(patches) },
            sourceId: sourceId,
            tracksHover: tracksHover,
            tracksPress: tracksPress,
            tracksFocus: tracksFocus
        )
    }

    public func flattenedNodes(depth: Int = 0) -> [(node: RenderNode, depth: Int)] {
        var result: [(RenderNode, Int)] = [(self, depth)]
        for child in children {
            result.append(contentsOf: child.flattenedNodes(depth: depth + 1))
        }
        return result
    }
}

public struct RuntimeSnapshot: Codable, Sendable, Equatable {
    public let appName: String
    public let screen: String
    public let screens: [String]
    public let canGoBack: Bool
    public let tokens: TokensSnapshot
    public let capabilities: [String]
    public let state: [String: RuntimeValue]
    public let sharedState: [String: RuntimeValue]
    public let derived: [String: RuntimeValue]
    public let tree: RenderNode
    public let revision: UInt64

    private enum CodingKeys: String, CodingKey {
        case appName = "app_name"
        case screen
        case screens
        case canGoBack = "can_go_back"
        case tokens
        case capabilities
        case state
        case sharedState = "shared_state"
        case derived
        case tree
        case revision
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        appName = try container.decode(String.self, forKey: .appName)
        screen = try container.decode(String.self, forKey: .screen)
        screens = try container.decodeIfPresent([String].self, forKey: .screens) ?? [screen]
        canGoBack = try container.decodeIfPresent(Bool.self, forKey: .canGoBack) ?? false
        tokens = try container.decode(TokensSnapshot.self, forKey: .tokens)
        capabilities = try container.decodeIfPresent([String].self, forKey: .capabilities) ?? []
        state = try container.decodeIfPresent([String: RuntimeValue].self, forKey: .state) ?? [:]
        sharedState = try container.decodeIfPresent([String: RuntimeValue].self, forKey: .sharedState) ?? [:]
        derived = try container.decodeIfPresent([String: RuntimeValue].self, forKey: .derived) ?? [:]
        tree = try container.decode(RenderNode.self, forKey: .tree)
        revision = try container.decode(UInt64.self, forKey: .revision)
    }

    public init(
        appName: String,
        screen: String,
        screens: [String]? = nil,
        canGoBack: Bool = false,
        tokens: TokensSnapshot,
        capabilities: [String],
        state: [String: RuntimeValue],
        sharedState: [String: RuntimeValue] = [:],
        derived: [String: RuntimeValue] = [:],
        tree: RenderNode,
        revision: UInt64
    ) {
        self.appName = appName
        self.screen = screen
        self.screens = screens ?? [screen]
        self.canGoBack = canGoBack
        self.tokens = tokens
        self.capabilities = capabilities
        self.state = state
        self.sharedState = sharedState
        self.derived = derived
        self.tree = tree
        self.revision = revision
    }

    public func applyingDiff(_ diff: RenderDiff) -> RuntimeSnapshot {
        let newScreen = diff.screen ?? screen
        let newScreens = diff.screens ?? screens
        let newCanGoBack = diff.canGoBack ?? canGoBack
        var newState = diff.replaceState ? [:] : state
        for (key, value) in diff.stateChanges {
            newState[key] = value
        }
        let newSharedState = diff.sharedState ?? sharedState
        let newTokens = (diff.tokensChanged ? diff.tokens : nil) ?? tokens
        let newTree: RenderNode
        if let fullTree = diff.fullTree {
            newTree = fullTree
        } else if !diff.nodePatches.isEmpty {
            let patchMap = Dictionary(uniqueKeysWithValues: diff.nodePatches.map { ($0.id, $0) })
            newTree = tree.applyingPatches(patchMap)
        } else {
            newTree = tree
        }
        return RuntimeSnapshot(
            appName: diff.appName ?? appName,
            screen: newScreen,
            screens: newScreens,
            canGoBack: newCanGoBack,
            tokens: newTokens,
            capabilities: capabilities,
            state: newState,
            sharedState: newSharedState,
            derived: derived,
            tree: newTree,
            revision: diff.revision
        )
    }
}

public struct NodePatch: Codable, Sendable, Equatable {
    public let id: String
    public let props: [ResolvedProp]
    public let activeBranch: Bool?

    private enum CodingKeys: String, CodingKey {
        case id
        case props
        case activeBranch = "active_branch"
    }

    public init(id: String, props: [ResolvedProp], activeBranch: Bool? = nil) {
        self.id = id
        self.props = props
        self.activeBranch = activeBranch
    }
}

public struct RenderDiff: Codable, Sendable, Equatable {
    public let revision: UInt64
    public let appName: String?
    public let screen: String?
    public let screens: [String]?
    public let canGoBack: Bool?
    public let replaceState: Bool
    public let stateChanges: [String: RuntimeValue]
    public let sharedState: [String: RuntimeValue]?
    public let tokensChanged: Bool
    public let tokens: TokensSnapshot?
    public let nodePatches: [NodePatch]
    public let fullTree: RenderNode?
    public let animations: [String]

    private enum CodingKeys: String, CodingKey {
        case revision
        case appName = "app_name"
        case screen
        case screens
        case canGoBack = "can_go_back"
        case replaceState = "replace_state"
        case stateChanges = "state_changes"
        case sharedState = "shared_state"
        case tokensChanged = "tokens_changed"
        case tokens
        case nodePatches = "node_patches"
        case fullTree = "full_tree"
        case animations
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        revision = try container.decode(UInt64.self, forKey: .revision)
        appName = try container.decodeIfPresent(String.self, forKey: .appName)
        screen = try container.decodeIfPresent(String.self, forKey: .screen)
        screens = try container.decodeIfPresent([String].self, forKey: .screens)
        canGoBack = try container.decodeIfPresent(Bool.self, forKey: .canGoBack)
        replaceState = try container.decodeIfPresent(Bool.self, forKey: .replaceState) ?? false
        stateChanges = try container.decode([String: RuntimeValue].self, forKey: .stateChanges)
        sharedState = try container.decodeIfPresent([String: RuntimeValue].self, forKey: .sharedState)
        tokensChanged = try container.decode(Bool.self, forKey: .tokensChanged)
        tokens = try container.decodeIfPresent(TokensSnapshot.self, forKey: .tokens)
        nodePatches = try container.decode([NodePatch].self, forKey: .nodePatches)
        fullTree = try container.decodeIfPresent(RenderNode.self, forKey: .fullTree)
        animations = try container.decodeIfPresent([String].self, forKey: .animations) ?? []
    }

    public init(
        revision: UInt64,
        appName: String? = nil,
        screen: String? = nil,
        screens: [String]? = nil,
        canGoBack: Bool? = nil,
        replaceState: Bool = false,
        stateChanges: [String: RuntimeValue] = [:],
        sharedState: [String: RuntimeValue]? = nil,
        tokensChanged: Bool = false,
        tokens: TokensSnapshot? = nil,
        nodePatches: [NodePatch] = [],
        fullTree: RenderNode? = nil,
        animations: [String] = []
    ) {
        self.revision = revision
        self.appName = appName
        self.screen = screen
        self.screens = screens
        self.canGoBack = canGoBack
        self.replaceState = replaceState
        self.stateChanges = stateChanges
        self.sharedState = sharedState
        self.tokensChanged = tokensChanged
        self.tokens = tokens
        self.nodePatches = nodePatches
        self.fullTree = fullTree
        self.animations = animations
    }
}

// MARK: - Rewrite Operations

public enum LiteralValue: Codable, Sendable, Equatable {
    case str(String)
    case int(Int64)
    case float(Double)
    case percent(Double)
    case bool(Bool)
    case keyword(String)

    private enum CodingKeys: String, CodingKey {
        case type
        case value
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        let type = try container.decode(String.self, forKey: .type)
        switch type {
        case "str":
            self = .str(try container.decode(String.self, forKey: .value))
        case "int":
            self = .int(try container.decode(Int64.self, forKey: .value))
        case "float":
            self = .float(try container.decode(Double.self, forKey: .value))
        case "percent":
            self = .percent(try container.decode(Double.self, forKey: .value))
        case "bool":
            self = .bool(try container.decode(Bool.self, forKey: .value))
        case "keyword":
            self = .keyword(try container.decode(String.self, forKey: .value))
        default:
            throw DecodingError.dataCorruptedError(
                forKey: .type,
                in: container,
                debugDescription: "Unknown LiteralValue type: \(type)"
            )
        }
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .str(let v):
            try container.encode("str", forKey: .type)
            try container.encode(v, forKey: .value)
        case .int(let v):
            try container.encode("int", forKey: .type)
            try container.encode(v, forKey: .value)
        case .float(let v):
            try container.encode("float", forKey: .type)
            try container.encode(v, forKey: .value)
        case .percent(let v):
            try container.encode("percent", forKey: .type)
            try container.encode(v, forKey: .value)
        case .bool(let v):
            try container.encode("bool", forKey: .type)
            try container.encode(v, forKey: .value)
        case .keyword(let v):
            try container.encode("keyword", forKey: .type)
            try container.encode(v, forKey: .value)
        }
    }
}

public enum RewriteOp: Codable, Sendable, Equatable {
    case setNodePropLiteral(nodeId: String, prop: String, value: LiteralValue)
    case setNodePropToken(nodeId: String, prop: String, tokenRef: String)
    case setNodePropIcon(nodeId: String, prop: String, iconRef: String)
    case removeNodeProp(nodeId: String, prop: String)
    case updateColorToken(name: String, light: String?, dark: String?)
    case updateNumberToken(category: TokenCategory, name: String, value: Double)
    case replaceScreen(screenName: String?, newSexpr: String)
    case toggleStackAxis(nodeId: String)
    case moveNode(nodeId: String, targetParentId: String, index: Int)

    private enum CodingKeys: String, CodingKey {
        case op
        case nodeId = "node_id"
        case prop
        case value
        case tokenRef = "token_ref"
        case iconRef = "icon_ref"
        case name
        case light
        case dark
        case category
        case screenName = "screen_name"
        case newSexpr = "new_sexpr"
        case targetParentId = "target_parent_id"
        case index
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        let op = try container.decode(String.self, forKey: .op)
        switch op {
        case "set_node_prop_literal":
            self = .setNodePropLiteral(
                nodeId: try container.decode(String.self, forKey: .nodeId),
                prop: try container.decode(String.self, forKey: .prop),
                value: try container.decode(LiteralValue.self, forKey: .value)
            )
        case "set_node_prop_token":
            self = .setNodePropToken(
                nodeId: try container.decode(String.self, forKey: .nodeId),
                prop: try container.decode(String.self, forKey: .prop),
                tokenRef: try container.decode(String.self, forKey: .tokenRef)
            )
        case "set_node_prop_icon":
            self = .setNodePropIcon(
                nodeId: try container.decode(String.self, forKey: .nodeId),
                prop: try container.decode(String.self, forKey: .prop),
                iconRef: try container.decode(String.self, forKey: .iconRef)
            )
        case "remove_node_prop":
            self = .removeNodeProp(
                nodeId: try container.decode(String.self, forKey: .nodeId),
                prop: try container.decode(String.self, forKey: .prop)
            )
        case "update_color_token":
            self = .updateColorToken(
                name: try container.decode(String.self, forKey: .name),
                light: try container.decodeIfPresent(String.self, forKey: .light),
                dark: try container.decodeIfPresent(String.self, forKey: .dark)
            )
        case "update_number_token":
            self = .updateNumberToken(
                category: try container.decode(TokenCategory.self, forKey: .category),
                name: try container.decode(String.self, forKey: .name),
                value: try container.decode(Double.self, forKey: .value)
            )
        case "replace_screen":
            self = .replaceScreen(
                screenName: try container.decodeIfPresent(String.self, forKey: .screenName),
                newSexpr: try container.decode(String.self, forKey: .newSexpr)
            )
        case "toggle_stack_axis":
            self = .toggleStackAxis(
                nodeId: try container.decode(String.self, forKey: .nodeId)
            )
        case "move_node":
            self = .moveNode(
                nodeId: try container.decode(String.self, forKey: .nodeId),
                targetParentId: try container.decode(String.self, forKey: .targetParentId),
                index: try container.decode(Int.self, forKey: .index)
            )
        default:
            throw DecodingError.dataCorruptedError(
                forKey: .op,
                in: container,
                debugDescription: "Unknown RewriteOp op: \(op)"
            )
        }
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .setNodePropLiteral(let nodeId, let prop, let value):
            try container.encode("set_node_prop_literal", forKey: .op)
            try container.encode(nodeId, forKey: .nodeId)
            try container.encode(prop, forKey: .prop)
            try container.encode(value, forKey: .value)
        case .setNodePropToken(let nodeId, let prop, let tokenRef):
            try container.encode("set_node_prop_token", forKey: .op)
            try container.encode(nodeId, forKey: .nodeId)
            try container.encode(prop, forKey: .prop)
            try container.encode(tokenRef, forKey: .tokenRef)
        case .setNodePropIcon(let nodeId, let prop, let iconRef):
            try container.encode("set_node_prop_icon", forKey: .op)
            try container.encode(nodeId, forKey: .nodeId)
            try container.encode(prop, forKey: .prop)
            try container.encode(iconRef, forKey: .iconRef)
        case .removeNodeProp(let nodeId, let prop):
            try container.encode("remove_node_prop", forKey: .op)
            try container.encode(nodeId, forKey: .nodeId)
            try container.encode(prop, forKey: .prop)
        case .updateColorToken(let name, let light, let dark):
            try container.encode("update_color_token", forKey: .op)
            try container.encode(name, forKey: .name)
            try container.encode(light, forKey: .light)
            try container.encode(dark, forKey: .dark)
        case .updateNumberToken(let category, let name, let value):
            try container.encode("update_number_token", forKey: .op)
            try container.encode(category, forKey: .category)
            try container.encode(name, forKey: .name)
            try container.encode(value, forKey: .value)
        case .replaceScreen(let screenName, let newSexpr):
            try container.encode("replace_screen", forKey: .op)
            try container.encode(screenName, forKey: .screenName)
            try container.encode(newSexpr, forKey: .newSexpr)
        case .toggleStackAxis(let nodeId):
            try container.encode("toggle_stack_axis", forKey: .op)
            try container.encode(nodeId, forKey: .nodeId)
        case .moveNode(let nodeId, let targetParentId, let index):
            try container.encode("move_node", forKey: .op)
            try container.encode(nodeId, forKey: .nodeId)
            try container.encode(targetParentId, forKey: .targetParentId)
            try container.encode(index, forKey: .index)
        }
    }
}

// MARK: - Live Preview Overlay & Selection Sync

public struct RefinelPreviewOverlay: Codable, Sendable, Equatable {
    public var nodeOverrides: [String: [String: ResolvedPropValue]]
    public var colorTokenOverrides: [String: RefinelColorPair]
    public var numberTokenOverrides: [String: Double]

    private enum CodingKeys: String, CodingKey {
        case nodeOverrides = "node_overrides"
        case colorTokenOverrides = "color_token_overrides"
        case numberTokenOverrides = "number_token_overrides"
    }

    public init(
        nodeOverrides: [String: [String: ResolvedPropValue]] = [:],
        colorTokenOverrides: [String: RefinelColorPair] = [:],
        numberTokenOverrides: [String: Double] = [:]
    ) {
        self.nodeOverrides = nodeOverrides
        self.colorTokenOverrides = colorTokenOverrides
        self.numberTokenOverrides = numberTokenOverrides
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        self.nodeOverrides = try container.decodeIfPresent([String: [String: ResolvedPropValue]].self, forKey: .nodeOverrides) ?? [:]
        self.colorTokenOverrides = try container.decodeIfPresent([String: RefinelColorPair].self, forKey: .colorTokenOverrides) ?? [:]
        self.numberTokenOverrides = try container.decodeIfPresent([String: Double].self, forKey: .numberTokenOverrides) ?? [:]
    }

    public var isEmpty: Bool {
        nodeOverrides.isEmpty && colorTokenOverrides.isEmpty && numberTokenOverrides.isEmpty
    }
}

public struct RefinelSelectionState: Codable, Sendable, Equatable {
    public let nodeId: String
    public let nodeKind: String
    public let screen: String
    public let property: String?
    public let aiRequest: String?
    public let props: [ResolvedProp]

    private enum CodingKeys: String, CodingKey {
        case nodeId = "node_id"
        case nodeKind = "node_kind"
        case screen
        case property
        case aiRequest = "ai_request"
        case props
    }

    public init(
        nodeId: String,
        nodeKind: String,
        screen: String,
        property: String? = nil,
        aiRequest: String? = nil,
        props: [ResolvedProp] = []
    ) {
        self.nodeId = nodeId
        self.nodeKind = nodeKind
        self.screen = screen
        self.property = property
        self.aiRequest = aiRequest
        self.props = props
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        self.nodeId = try container.decode(String.self, forKey: .nodeId)
        self.nodeKind = try container.decode(String.self, forKey: .nodeKind)
        self.screen = try container.decode(String.self, forKey: .screen)
        self.property = try container.decodeIfPresent(String.self, forKey: .property)
        self.aiRequest = try container.decodeIfPresent(String.self, forKey: .aiRequest)
        self.props = try container.decodeIfPresent([ResolvedProp].self, forKey: .props) ?? []
    }
}

// MARK: - Comparison Variants

public struct VariantSnapshot: Codable, Sendable, Equatable, Identifiable {
    public let id: String
    public let title: String
    public let snapshot: RuntimeSnapshot
    public let sharedStateKeys: [String]
    public let localStateKeys: [String]

    private enum CodingKeys: String, CodingKey {
        case id
        case title
        case snapshot
        case sharedStateKeys = "shared_state_keys"
        case localStateKeys = "local_state_keys"
    }

    public init(
        id: String,
        title: String,
        snapshot: RuntimeSnapshot,
        sharedStateKeys: [String] = [],
        localStateKeys: [String] = []
    ) {
        self.id = id
        self.title = title
        self.snapshot = snapshot
        self.sharedStateKeys = sharedStateKeys
        self.localStateKeys = localStateKeys
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        self.id = try container.decode(String.self, forKey: .id)
        self.title = try container.decode(String.self, forKey: .title)
        self.snapshot = try container.decode(RuntimeSnapshot.self, forKey: .snapshot)
        self.sharedStateKeys = try container.decodeIfPresent([String].self, forKey: .sharedStateKeys) ?? []
        self.localStateKeys = try container.decodeIfPresent([String].self, forKey: .localStateKeys) ?? []
    }
}

// MARK: - WebSocket Messages

public enum ServerMessage: Codable, Sendable, Equatable {
    case snapshot(snapshot: RuntimeSnapshot, source: String, canUndo: Bool = false, canRedo: Bool = false)
    case diff(diff: RenderDiff, canUndo: Bool = false, canRedo: Bool = false)
    case variants(active: Bool, variants: [VariantSnapshot], canUndo: Bool = false, canRedo: Bool = false)
    case capabilityRequest(requestId: String, capability: String, args: [RuntimeValue])
    case editAck(ok: Bool, revision: UInt64, error: String?)
    case error(message: String)
    case previewPatch(RefinelPreviewOverlay)
    case clearPreview
    case selectionSync(selection: RefinelSelectionState?)
    case dragLockState(active: Bool)

    private enum CodingKeys: String, CodingKey {
        case type
        case snapshot
        case source
        case diff
        case active
        case variants
        case canUndo = "can_undo"
        case canRedo = "can_redo"
        case requestId = "request_id"
        case capability
        case args
        case ok
        case revision
        case error
        case message
        case nodeOverrides = "node_overrides"
        case colorTokenOverrides = "color_token_overrides"
        case numberTokenOverrides = "number_token_overrides"
        case selection
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        let type = try container.decode(String.self, forKey: .type)
        switch type {
        case "snapshot":
            self = .snapshot(
                snapshot: try container.decode(RuntimeSnapshot.self, forKey: .snapshot),
                source: try container.decode(String.self, forKey: .source),
                canUndo: try container.decodeIfPresent(Bool.self, forKey: .canUndo) ?? false,
                canRedo: try container.decodeIfPresent(Bool.self, forKey: .canRedo) ?? false
            )
        case "diff":
            self = .diff(
                diff: try container.decode(RenderDiff.self, forKey: .diff),
                canUndo: try container.decodeIfPresent(Bool.self, forKey: .canUndo) ?? false,
                canRedo: try container.decodeIfPresent(Bool.self, forKey: .canRedo) ?? false
            )
        case "variants":
            self = .variants(
                active: try container.decode(Bool.self, forKey: .active),
                variants: try container.decodeIfPresent([VariantSnapshot].self, forKey: .variants) ?? [],
                canUndo: try container.decodeIfPresent(Bool.self, forKey: .canUndo) ?? false,
                canRedo: try container.decodeIfPresent(Bool.self, forKey: .canRedo) ?? false
            )
        case "capability_request":
            self = .capabilityRequest(
                requestId: try container.decode(String.self, forKey: .requestId),
                capability: try container.decode(String.self, forKey: .capability),
                args: try container.decode([RuntimeValue].self, forKey: .args)
            )
        case "edit_ack":
            self = .editAck(
                ok: try container.decode(Bool.self, forKey: .ok),
                revision: try container.decode(UInt64.self, forKey: .revision),
                error: try container.decodeIfPresent(String.self, forKey: .error)
            )
        case "error":
            self = .error(message: try container.decode(String.self, forKey: .message))
        case "preview_patch":
            let overlay = RefinelPreviewOverlay(
                nodeOverrides: try container.decodeIfPresent([String: [String: ResolvedPropValue]].self, forKey: .nodeOverrides) ?? [:],
                colorTokenOverrides: try container.decodeIfPresent([String: RefinelColorPair].self, forKey: .colorTokenOverrides) ?? [:],
                numberTokenOverrides: try container.decodeIfPresent([String: Double].self, forKey: .numberTokenOverrides) ?? [:]
            )
            self = .previewPatch(overlay)
        case "clear_preview":
            self = .clearPreview
        case "selection_sync":
            self = .selectionSync(selection: try container.decodeIfPresent(RefinelSelectionState.self, forKey: .selection))
        case "drag_lock_state":
            self = .dragLockState(active: try container.decode(Bool.self, forKey: .active))
        default:
            throw DecodingError.dataCorruptedError(
                forKey: .type,
                in: container,
                debugDescription: "Unknown ServerMessage type: \(type)"
            )
        }
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .snapshot(let snapshot, let source, let canUndo, let canRedo):
            try container.encode("snapshot", forKey: .type)
            try container.encode(snapshot, forKey: .snapshot)
            try container.encode(source, forKey: .source)
            try container.encode(canUndo, forKey: .canUndo)
            try container.encode(canRedo, forKey: .canRedo)
        case .diff(let diff, let canUndo, let canRedo):
            try container.encode("diff", forKey: .type)
            try container.encode(diff, forKey: .diff)
            try container.encode(canUndo, forKey: .canUndo)
            try container.encode(canRedo, forKey: .canRedo)
        case .variants(let active, let variants, let canUndo, let canRedo):
            try container.encode("variants", forKey: .type)
            try container.encode(active, forKey: .active)
            try container.encode(variants, forKey: .variants)
            try container.encode(canUndo, forKey: .canUndo)
            try container.encode(canRedo, forKey: .canRedo)
        case .capabilityRequest(let requestId, let capability, let args):
            try container.encode("capability_request", forKey: .type)
            try container.encode(requestId, forKey: .requestId)
            try container.encode(capability, forKey: .capability)
            try container.encode(args, forKey: .args)
        case .editAck(let ok, let revision, let error):
            try container.encode("edit_ack", forKey: .type)
            try container.encode(ok, forKey: .ok)
            try container.encode(revision, forKey: .revision)
            try container.encode(error, forKey: .error)
        case .error(let message):
            try container.encode("error", forKey: .type)
            try container.encode(message, forKey: .message)
        case .previewPatch(let overlay):
            try container.encode("preview_patch", forKey: .type)
            try container.encode(overlay.nodeOverrides, forKey: .nodeOverrides)
            try container.encode(overlay.colorTokenOverrides, forKey: .colorTokenOverrides)
            try container.encode(overlay.numberTokenOverrides, forKey: .numberTokenOverrides)
        case .clearPreview:
            try container.encode("clear_preview", forKey: .type)
        case .selectionSync(let selection):
            try container.encode("selection_sync", forKey: .type)
            try container.encode(selection, forKey: .selection)
        case .dragLockState(let active):
            try container.encode("drag_lock_state", forKey: .type)
            try container.encode(active, forKey: .active)
        }
    }
}

public enum ClientMessage: Codable, Sendable, Equatable {
    case invokeAction(action: String, args: [RuntimeValue])
    case invokeEvent(event: String, sourceId: String)
    case setState(name: String, value: RuntimeValue)
    case setViewport(width: Double, height: Double)
    case setInteractionState(hovered: [String], pressed: [String], focused: String?)
    case selectNode(nodeId: String?, property: String?, aiRequest: String?)
    case commitEdit(ops: [RewriteOp])
    case undo
    case redo
    case invokeVariantAction(variantId: String, action: String, args: [RuntimeValue])
    case setVariantState(variantId: String, name: String, value: RuntimeValue)
    case adoptVariant(variantId: String)
    case dismissVariants
    case capabilityResult(requestId: String, ok: Bool, value: RuntimeValue?, error: String?)
    case setMockMode(enabled: Bool)
    case previewPatch(RefinelPreviewOverlay)
    case clearPreview
    case setDragLock(active: Bool)

    private enum CodingKeys: String, CodingKey {
        case type
        case action
        case args
        case event
        case sourceId = "source_id"
        case name
        case hovered
        case pressed
        case focused
        case nodeId = "node_id"
        case property
        case aiRequest = "ai_request"
        case ops
        case variantId = "variant_id"
        case requestId = "request_id"
        case ok
        case value
        case error
        case enabled
        case nodeOverrides = "node_overrides"
        case colorTokenOverrides = "color_token_overrides"
        case numberTokenOverrides = "number_token_overrides"
        case active
        case width
        case height
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        let type = try container.decode(String.self, forKey: .type)
        switch type {
        case "invoke_action":
            self = .invokeAction(
                action: try container.decode(String.self, forKey: .action),
                args: try container.decodeIfPresent([RuntimeValue].self, forKey: .args) ?? []
            )
        case "invoke_event":
            self = .invokeEvent(
                event: try container.decode(String.self, forKey: .event),
                sourceId: try container.decode(String.self, forKey: .sourceId)
            )
        case "set_state":
            self = .setState(
                name: try container.decode(String.self, forKey: .name),
                value: try container.decode(RuntimeValue.self, forKey: .value)
            )
        case "set_viewport":
            self = .setViewport(
                width: try container.decode(Double.self, forKey: .width),
                height: try container.decode(Double.self, forKey: .height)
            )
        case "set_interaction_state":
            self = .setInteractionState(
                hovered: try container.decodeIfPresent([String].self, forKey: .hovered) ?? [],
                pressed: try container.decodeIfPresent([String].self, forKey: .pressed) ?? [],
                focused: try container.decodeIfPresent(String.self, forKey: .focused)
            )
        case "select_node":
            self = .selectNode(
                nodeId: try container.decodeIfPresent(String.self, forKey: .nodeId),
                property: try container.decodeIfPresent(String.self, forKey: .property),
                aiRequest: try container.decodeIfPresent(String.self, forKey: .aiRequest)
            )
        case "commit_edit":
            self = .commitEdit(ops: try container.decode([RewriteOp].self, forKey: .ops))
        case "undo":
            self = .undo
        case "redo":
            self = .redo
        case "invoke_variant_action":
            self = .invokeVariantAction(
                variantId: try container.decode(String.self, forKey: .variantId),
                action: try container.decode(String.self, forKey: .action),
                args: try container.decodeIfPresent([RuntimeValue].self, forKey: .args) ?? []
            )
        case "set_variant_state":
            self = .setVariantState(
                variantId: try container.decode(String.self, forKey: .variantId),
                name: try container.decode(String.self, forKey: .name),
                value: try container.decode(RuntimeValue.self, forKey: .value)
            )
        case "adopt_variant":
            self = .adoptVariant(variantId: try container.decode(String.self, forKey: .variantId))
        case "dismiss_variants":
            self = .dismissVariants
        case "capability_result":
            self = .capabilityResult(
                requestId: try container.decode(String.self, forKey: .requestId),
                ok: try container.decode(Bool.self, forKey: .ok),
                value: try container.decodeIfPresent(RuntimeValue.self, forKey: .value),
                error: try container.decodeIfPresent(String.self, forKey: .error)
            )
        case "set_mock_mode":
            self = .setMockMode(enabled: try container.decode(Bool.self, forKey: .enabled))
        case "preview_patch":
            let overlay = RefinelPreviewOverlay(
                nodeOverrides: try container.decodeIfPresent([String: [String: ResolvedPropValue]].self, forKey: .nodeOverrides) ?? [:],
                colorTokenOverrides: try container.decodeIfPresent([String: RefinelColorPair].self, forKey: .colorTokenOverrides) ?? [:],
                numberTokenOverrides: try container.decodeIfPresent([String: Double].self, forKey: .numberTokenOverrides) ?? [:]
            )
            self = .previewPatch(overlay)
        case "clear_preview":
            self = .clearPreview
        case "set_drag_lock":
            self = .setDragLock(active: try container.decode(Bool.self, forKey: .active))
        default:
            throw DecodingError.dataCorruptedError(
                forKey: .type,
                in: container,
                debugDescription: "Unknown ClientMessage type: \(type)"
            )
        }
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .invokeAction(let action, let args):
            try container.encode("invoke_action", forKey: .type)
            try container.encode(action, forKey: .action)
            try container.encode(args, forKey: .args)
        case .invokeEvent(let event, let sourceId):
            try container.encode("invoke_event", forKey: .type)
            try container.encode(event, forKey: .event)
            try container.encode(sourceId, forKey: .sourceId)
        case .setState(let name, let value):
            try container.encode("set_state", forKey: .type)
            try container.encode(name, forKey: .name)
            try container.encode(value, forKey: .value)
        case .setViewport(let width, let height):
            try container.encode("set_viewport", forKey: .type)
            try container.encode(width, forKey: .width)
            try container.encode(height, forKey: .height)
        case .setInteractionState(let hovered, let pressed, let focused):
            try container.encode("set_interaction_state", forKey: .type)
            try container.encode(hovered, forKey: .hovered)
            try container.encode(pressed, forKey: .pressed)
            try container.encodeIfPresent(focused, forKey: .focused)
        case .selectNode(let nodeId, let property, let aiRequest):
            try container.encode("select_node", forKey: .type)
            try container.encode(nodeId, forKey: .nodeId)
            try container.encode(property, forKey: .property)
            try container.encode(aiRequest, forKey: .aiRequest)
        case .commitEdit(let ops):
            try container.encode("commit_edit", forKey: .type)
            try container.encode(ops, forKey: .ops)
        case .undo:
            try container.encode("undo", forKey: .type)
        case .redo:
            try container.encode("redo", forKey: .type)
        case .invokeVariantAction(let variantId, let action, let args):
            try container.encode("invoke_variant_action", forKey: .type)
            try container.encode(variantId, forKey: .variantId)
            try container.encode(action, forKey: .action)
            try container.encode(args, forKey: .args)
        case .setVariantState(let variantId, let name, let value):
            try container.encode("set_variant_state", forKey: .type)
            try container.encode(variantId, forKey: .variantId)
            try container.encode(name, forKey: .name)
            try container.encode(value, forKey: .value)
        case .adoptVariant(let variantId):
            try container.encode("adopt_variant", forKey: .type)
            try container.encode(variantId, forKey: .variantId)
        case .dismissVariants:
            try container.encode("dismiss_variants", forKey: .type)
        case .capabilityResult(let requestId, let ok, let value, let error):
            try container.encode("capability_result", forKey: .type)
            try container.encode(requestId, forKey: .requestId)
            try container.encode(ok, forKey: .ok)
            try container.encode(value, forKey: .value)
            try container.encode(error, forKey: .error)
        case .setMockMode(let enabled):
            try container.encode("set_mock_mode", forKey: .type)
            try container.encode(enabled, forKey: .enabled)
        case .previewPatch(let overlay):
            try container.encode("preview_patch", forKey: .type)
            try container.encode(overlay.nodeOverrides, forKey: .nodeOverrides)
            try container.encode(overlay.colorTokenOverrides, forKey: .colorTokenOverrides)
            try container.encode(overlay.numberTokenOverrides, forKey: .numberTokenOverrides)
        case .clearPreview:
            try container.encode("clear_preview", forKey: .type)
        case .setDragLock(let active):
            try container.encode("set_drag_lock", forKey: .type)
            try container.encode(active, forKey: .active)
        }
    }
}

// MARK: - Hex Color Utilities

public struct RefinelRGBA: Sendable, Equatable, Hashable {
    public let red: Double
    public let green: Double
    public let blue: Double
    public let alpha: Double

    public init(red: Double, green: Double, blue: Double, alpha: Double = 1.0) {
        self.red = min(max(red, 0.0), 1.0)
        self.green = min(max(green, 0.0), 1.0)
        self.blue = min(max(blue, 0.0), 1.0)
        self.alpha = min(max(alpha, 0.0), 1.0)
    }

    public init?(hex: String) {
        let trimmed = hex.trimmingCharacters(in: .whitespacesAndNewlines)
        let raw = trimmed.hasPrefix("#") ? String(trimmed.dropFirst()) : trimmed
        guard raw.count == 6 || raw.count == 8, let value = UInt64(raw, radix: 16) else {
            return nil
        }
        if raw.count == 6 {
            let r = Double((value >> 16) & 0xFF) / 255.0
            let g = Double((value >> 8) & 0xFF) / 255.0
            let b = Double(value & 0xFF) / 255.0
            self.init(red: r, green: g, blue: b, alpha: 1.0)
        } else {
            let r = Double((value >> 24) & 0xFF) / 255.0
            let g = Double((value >> 16) & 0xFF) / 255.0
            let b = Double((value >> 8) & 0xFF) / 255.0
            let a = Double(value & 0xFF) / 255.0
            self.init(red: r, green: g, blue: b, alpha: a)
        }
    }

    public var hexString: String {
        let r = Int((red * 255.0).rounded())
        let g = Int((green * 255.0).rounded())
        let b = Int((blue * 255.0).rounded())
        let a = Int((alpha * 255.0).rounded())
        if a < 255 {
            return String(format: "#%02X%02X%02X%02X", r, g, b, a)
        } else {
            return String(format: "#%02X%02X%02X", r, g, b)
        }
    }

    public var swiftUIColor: Color {
        Color(.sRGB, red: red, green: green, blue: blue, opacity: alpha)
    }
}

public extension Color {
    init?(refinelHex hex: String) {
        guard let rgba = RefinelRGBA(hex: hex) else {
            return nil
        }
        self = rgba.swiftUIColor
    }

    func toHexString() -> String {
        #if canImport(AppKit)
        let nsColor = NSColor(self)
        if let converted = nsColor.usingColorSpace(.sRGB) {
            var r: CGFloat = 0
            var g: CGFloat = 0
            var b: CGFloat = 0
            var a: CGFloat = 1
            converted.getRed(&r, green: &g, blue: &b, alpha: &a)
            return RefinelRGBA(red: Double(r), green: Double(g), blue: Double(b), alpha: Double(a)).hexString
        }
        if let srgb = CGColorSpace(name: CGColorSpace.sRGB),
           let converted = nsColor.cgColor.converted(to: srgb, intent: .defaultIntent, options: nil),
           let components = converted.components, components.count >= 3 {
            let alpha = components.count >= 4 ? Double(components[3]) : 1.0
            return RefinelRGBA(
                red: Double(components[0]),
                green: Double(components[1]),
                blue: Double(components[2]),
                alpha: alpha
            ).hexString
        }
        return "#000000"
        #elseif canImport(UIKit)
        let uiColor = UIColor(self)
        var r: CGFloat = 0
        var g: CGFloat = 0
        var b: CGFloat = 0
        var a: CGFloat = 1
        if uiColor.getRed(&r, green: &g, blue: &b, alpha: &a) {
            return RefinelRGBA(red: Double(r), green: Double(g), blue: Double(b), alpha: Double(a)).hexString
        }
        if let srgb = CGColorSpace(name: CGColorSpace.sRGB),
           let converted = uiColor.cgColor.converted(to: srgb, intent: .defaultIntent, options: nil),
           let components = converted.components, components.count >= 3 {
            let alpha = components.count >= 4 ? Double(components[3]) : 1.0
            return RefinelRGBA(
                red: Double(components[0]),
                green: Double(components[1]),
                blue: Double(components[2]),
                alpha: alpha
            ).hexString
        }
        return "#000000"
        #else
        return "#000000"
        #endif
    }
}
