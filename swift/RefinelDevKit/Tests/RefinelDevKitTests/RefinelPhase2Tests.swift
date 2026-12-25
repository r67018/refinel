import Foundation
import SwiftUI
import XCTest
@testable import RefinelDevKit

final class RefinelPhase2Tests: XCTestCase {
    private let encoder = JSONEncoder()
    private let decoder = JSONDecoder()

    // MARK: - Protocol Decoding (RadialGradient, Derived, If Transition)

    func testRadialGradientProtocolDecodingAndRoundtrip() throws {
        let rawJSON = """
        {
            "type": "radial_gradient",
            "stops": [
                { "light": "#2563EB", "dark": "#60A5FA", "position": 0.0 },
                { "light": "#7C3AED", "dark": "#A78BFA", "position": 1.0 }
            ]
        }
        """
        let decoded = try decoder.decode(ResolvedPropValue.self, from: Data(rawJSON.utf8))
        let expected = ResolvedPropValue.radialGradient(stops: [
            ResolvedGradientStop(light: "#2563EB", dark: "#60A5FA", position: 0.0),
            ResolvedGradientStop(light: "#7C3AED", dark: "#A78BFA", position: 1.0)
        ])
        XCTAssertEqual(decoded, expected)

        let reencoded = try encoder.encode(decoded)
        let jsonObj = try XCTUnwrap(try JSONSerialization.jsonObject(with: reencoded) as? [String: Any])
        XCTAssertEqual(jsonObj["type"] as? String, "radial_gradient")
        let stops = try XCTUnwrap(jsonObj["stops"] as? [[String: Any]])
        XCTAssertEqual(stops.count, 2)
        XCTAssertEqual(try decoder.decode(ResolvedPropValue.self, from: reencoded), expected)
    }

    func testSnapshotDerivedFieldDecodingAndBackwardCompatibility() throws {
        let withDerivedJSON = """
        {
            "app_name": "DerivedApp",
            "screen": "Home",
            "tokens": { "colors": [], "spaces": [], "radii": [] },
            "capabilities": ["device/uuid", "clock/now-ms"],
            "state": { "count": { "type": "int", "value": 3 } },
            "derived": {
                "doubled": { "type": "int", "value": 6 },
                "label": { "type": "string", "value": "Total: 6" }
            },
            "tree": { "id": "root", "kind": "vstack", "props": [], "children": [] },
            "revision": 1
        }
        """
        let snap = try decoder.decode(RuntimeSnapshot.self, from: Data(withDerivedJSON.utf8))
        XCTAssertEqual(snap.derived["doubled"], .int(6))
        XCTAssertEqual(snap.derived["label"], .string("Total: 6"))
        XCTAssertEqual(snap.capabilities, ["device/uuid", "clock/now-ms"])

        // Applying a diff preserves derived dictionary when unchanged.
        let afterDiff = snap.applyingDiff(RenderDiff(revision: 2, stateChanges: ["count": .int(4)]))
        XCTAssertEqual(afterDiff.state["count"], .int(4))
        XCTAssertEqual(afterDiff.derived["doubled"], .int(6))

        // Omitting `derived` defaults to empty dictionary cleanly.
        let legacyJSON = """
        {
            "app_name": "LegacyApp",
            "screen": "Home",
            "tokens": { "colors": [], "spaces": [], "radii": [] },
            "capabilities": [],
            "state": {},
            "tree": { "id": "root", "kind": "vstack", "props": [], "children": [] },
            "revision": 1
        }
        """
        let legacySnap = try decoder.decode(RuntimeSnapshot.self, from: Data(legacyJSON.utf8))
        XCTAssertTrue(legacySnap.derived.isEmpty)
    }

    func testIfTransitionAndPhase2NodePropsDecoding() throws {
        let rawJSON = """
        {
            "id": "banner_if",
            "kind": "if",
            "props": [
                {
                    "name": "transition",
                    "value": { "type": "keyword", "value": "slide-down" },
                    "provenance": { "kind": "literal", "source": ":slide-down" }
                },
                {
                    "name": "duration",
                    "value": { "type": "number", "value": 300 },
                    "provenance": { "kind": "literal", "source": "300" }
                }
            ],
            "active_branch": true,
            "children": [
                { "id": "banner_box", "kind": "box", "props": [], "children": [] }
            ]
        }
        """
        let ifNode = try decoder.decode(RenderNode.self, from: Data(rawJSON.utf8))
        XCTAssertEqual(ifNode.activeBranch, true)
        XCTAssertEqual(ifNode.prop(named: "transition")?.value, .keyword(value: "slide-down"))
        XCTAssertEqual(ifNode.prop(named: "duration")?.value, .number(value: 300))
        XCTAssertNotNil(RefinelRendererHelpers.resolveIfTransition(ifNode.prop(named: "transition")?.value))
        XCTAssertEqual(
            RefinelRendererHelpers.resolvedIfTransitionDurationSec(ifNode.prop(named: "duration")?.value),
            0.3,
            accuracy: 1e-6
        )
    }

    // MARK: - Overlay Filtering & Hoisting (M3, R2-m1)

    func testSheetDialogAlertZeroFootprintAndHoistingCollection() {
        let title = RenderNode(id: "title", kind: "text")
        let sheet = RenderNode(id: "settings_sheet", kind: "sheet", children: [RenderNode(id: "sheet_body", kind: "text")])
        let dialog = RenderNode(id: "confirm_dialog", kind: "dialog", children: [RenderNode(id: "dialog_body", kind: "text")])
        let alert = RenderNode(id: "warn_alert", kind: "alert")
        let nested = RenderNode(id: "inner", kind: "box", children: [dialog])
        let root = RenderNode(id: "root", kind: "vstack", children: [title, sheet, nested, alert])

        XCTAssertEqual(RefinelRendererHelpers.filterLayoutChildren(root.children).map(\.id), ["title", "inner"])
        XCTAssertEqual(RefinelRendererHelpers.collectSheetNodes(root).map(\.id), ["settings_sheet"])
        XCTAssertEqual(RefinelRendererHelpers.collectDialogNodes(root).map(\.id), ["confirm_dialog"])
        XCTAssertEqual(RefinelRendererHelpers.collectAlertNodes(root).map(\.id), ["warn_alert"])

        XCTAssertEqual(RefinelRendererHelpers.adaptiveNeutralSurface(for: .light).toHexString(), "#FFFFFF")
        XCTAssertEqual(RefinelRendererHelpers.adaptiveNeutralSurface(for: .dark).toHexString(), "#1C1C1E")
    }

    func testDialogHoistsInsideSheetWhenSheetIsOpenAndScaleTransitionParity() {
        func makeTree(sheetOpen: Bool, dialogOpen: Bool) -> RenderNode {
            RenderNode(
                id: "root",
                kind: "vstack",
                children: [
                    RenderNode(
                        id: "s1",
                        kind: "sheet",
                        props: [
                            ResolvedProp(
                                name: "bind",
                                value: .stateBind(stateName: "sheet-open", value: sheetOpen ? "true" : "false"),
                                provenance: .expression(source: "sheet-open")
                            )
                        ],
                        children: [RenderNode(id: "s_txt", kind: "text")]
                    ),
                    RenderNode(
                        id: "d1",
                        kind: "dialog",
                        props: [
                            ResolvedProp(
                                name: "bind",
                                value: .stateBind(stateName: "dialog-open", value: dialogOpen ? "true" : "false"),
                                provenance: .expression(source: "dialog-open")
                            )
                        ],
                        children: [RenderNode(id: "d_txt", kind: "text")]
                    )
                ]
            )
        }

        // When no sheet is open, root hosts the dialog overlay.
        let closedSheetTree = makeTree(sheetOpen: false, dialogOpen: true)
        XCTAssertFalse(RefinelRendererHelpers.hasAnyOpenSheet(in: closedSheetTree))
        XCTAssertTrue(RefinelRendererHelpers.hasAnyOpenDialog(in: closedSheetTree))
        XCTAssertTrue(RefinelRendererHelpers.shouldHostDialogAtRoot(in: closedSheetTree))

        // When a sheet is open alongside a dialog, root suppresses its dialog overlay
        // so the dialog renders once inside the sheet's `.overlay` above the sheet (A1).
        let openBothTree = makeTree(sheetOpen: true, dialogOpen: true)
        XCTAssertTrue(RefinelRendererHelpers.hasAnyOpenSheet(in: openBothTree))
        XCTAssertTrue(RefinelRendererHelpers.hasAnyOpenDialog(in: openBothTree))
        XCTAssertFalse(RefinelRendererHelpers.shouldHostDialogAtRoot(in: openBothTree))

        // A3: `:scale` transition parity across all runtimes is 0.85.
        XCTAssertEqual(RefinelRendererHelpers.ifScaleTransitionScale, 0.85, accuracy: 1e-6)
        XCTAssertNotNil(RefinelRendererHelpers.resolveIfTransition(.keyword(value: "scale")))
    }

    // MARK: - Tabs M5 Deterministic Unmatched Fallback

    func testTabsUnmatchedFallbackRule() {
        func makeTab(id: String, value: String, disabled: Bool = false) -> RenderNode {
            var props: [ResolvedProp] = [
                ResolvedProp(name: "value", value: .string(value: value), provenance: .literal(source: "\"\(value)\"")),
                ResolvedProp(name: "label", value: .string(value: value.capitalized), provenance: .literal(source: "\"\(value)\""))
            ]
            if disabled {
                props.append(ResolvedProp(name: "disabled", value: .bool(value: true), provenance: .literal(source: "true")))
            }
            return RenderNode(id: id, kind: "tab", props: props)
        }

        let tabs = [
            makeTab(id: "t0", value: "overview", disabled: true),
            makeTab(id: "t1", value: "details", disabled: false),
            makeTab(id: "t2", value: "settings", disabled: false)
        ]

        // Exact match selects matching tab.
        XCTAssertEqual(RefinelRendererHelpers.resolveActiveTabIndex(tabs: tabs, boundValue: "settings"), 2)
        // Unmatched / empty state selects first enabled tab (index 1, skipping disabled index 0).
        XCTAssertEqual(RefinelRendererHelpers.resolveActiveTabIndex(tabs: tabs, boundValue: ""), 1)
        XCTAssertEqual(RefinelRendererHelpers.resolveActiveTabIndex(tabs: tabs, boundValue: "unknown"), 1)

        // All tabs disabled falls back safely to index 0.
        let allDisabled = [
            makeTab(id: "d0", value: "a", disabled: true),
            makeTab(id: "d1", value: "b", disabled: true)
        ]
        XCTAssertEqual(RefinelRendererHelpers.resolveActiveTabIndex(tabs: allDisabled, boundValue: "missing"), 0)

        // Empty list returns 0 safely.
        XCTAssertEqual(RefinelRendererHelpers.resolveActiveTabIndex(tabs: [], boundValue: "x"), 0)
    }

    // MARK: - Unicode-Scalar :max-length (M9)

    func testUnicodeScalarMaxLengthTruncation() {
        XCTAssertEqual(RefinelRendererHelpers.truncateUnicodeScalars("abcdef", maxLength: 5), "abcde")
        XCTAssertEqual(RefinelRendererHelpers.truncateUnicodeScalars("abc", maxLength: 5), "abc")
        // Emoji counts as 1 Unicode scalar (matching Rust chars().count() and Kotlin codePointCount).
        XCTAssertEqual(RefinelRendererHelpers.truncateUnicodeScalars("a😀b", maxLength: 3), "a😀b")
        XCTAssertEqual(RefinelRendererHelpers.truncateUnicodeScalars("a😀b", maxLength: 2), "a😀")
        XCTAssertEqual(RefinelRendererHelpers.truncateUnicodeScalars("a😀b", maxLength: 1), "a")
        XCTAssertEqual(RefinelRendererHelpers.truncateUnicodeScalars("a😀b", maxLength: 0), "")
        XCTAssertEqual(RefinelRendererHelpers.truncateUnicodeScalars("a😀b", maxLength: -3), "")

        XCTAssertEqual(RefinelRendererHelpers.resolvedMaxLength(.number(value: 5)), 5)
        XCTAssertEqual(RefinelRendererHelpers.resolvedMaxLength(.number(value: 0)), 0)
        XCTAssertNil(RefinelRendererHelpers.resolvedMaxLength(.number(value: -1)))
        XCTAssertNil(RefinelRendererHelpers.resolvedMaxLength(.string(value: "5")))
    }

    // MARK: - Radial Gradient, Border Style, Structured Shadow, Keyboard Type, RTL

    func testRadialGradientRadiusParityAndStops() {
        XCTAssertEqual(RefinelRendererHelpers.radialGradientEndRadius(width: 300, height: 120), 60.0, accuracy: 1e-6)
        XCTAssertEqual(RefinelRendererHelpers.radialGradientEndRadius(width: 100, height: 260), 50.0, accuracy: 1e-6)
        XCTAssertEqual(RefinelRendererHelpers.radialGradientEndRadius(width: 200, height: 200), 100.0, accuracy: 1e-6)

        let stops = [
            ResolvedGradientStop(light: "#FF0000", dark: "#00FF00", position: 0.0),
            ResolvedGradientStop(light: "#0000FF", dark: "#FFFF00", position: 1.0)
        ]
        let lightResolved = RefinelRendererHelpers.resolvedGradientStops(stops, colorScheme: .light)
        let darkResolved = RefinelRendererHelpers.resolvedGradientStops(stops, colorScheme: .dark)
        XCTAssertEqual(lightResolved.count, 2)
        XCTAssertEqual(lightResolved[0].color.toHexString(), "#FF0000")
        XCTAssertEqual(lightResolved[1].location, 1.0, accuracy: 1e-6)
        XCTAssertEqual(darkResolved[0].color.toHexString(), "#00FF00")
        XCTAssertEqual(darkResolved[1].color.toHexString(), "#FFFF00")
    }

    func testBorderStyleStructuredShadowKeyboardTypeAndLayoutDirection() {
        XCTAssertEqual(RefinelRendererHelpers.resolveBorderStyle(nil), .solid)
        XCTAssertEqual(RefinelRendererHelpers.resolveBorderStyle(.keyword(value: ":dashed")), .dashed)
        XCTAssertEqual(RefinelRendererHelpers.resolveBorderStyle(.keyword(value: "dotted")), .dotted)

        let dashed = RefinelRendererHelpers.strokeStyle(width: 2, style: .dashed)
        XCTAssertEqual(dashed.lineCap, .butt)
        XCTAssertEqual(dashed.dash, [8, 6])

        let dotted = RefinelRendererHelpers.strokeStyle(width: 2, style: .dotted)
        XCTAssertEqual(dotted.lineCap, .round)
        XCTAssertEqual(dotted.dash, [0.01, 5])

        XCTAssertFalse(RefinelRendererHelpers.hasStructuredShadow(["shadow": .number(value: 20)]))
        XCTAssertTrue(RefinelRendererHelpers.hasStructuredShadow(["shadow-blur": .number(value: 16)]))
        XCTAssertTrue(RefinelRendererHelpers.hasStructuredShadow(["shadow-color": .color(light: "#2563EB", dark: "#60A5FA")]))

        let explicitShadow = RefinelRendererHelpers.resolvedStructuredShadowColor(
            ["shadow-color": .color(light: "#2563EB", dark: "#60A5FA")],
            colorScheme: .light
        )
        XCTAssertEqual(explicitShadow.toHexString(), "#2563EB")

        XCTAssertEqual(RefinelRendererHelpers.resolveKeyboardTypeKind(.keyword(value: "email")), .email)
        XCTAssertEqual(RefinelRendererHelpers.resolveKeyboardTypeKind(.keyword(value: ":number")), .number)
        XCTAssertEqual(RefinelRendererHelpers.resolveKeyboardTypeKind(.keyword(value: "decimal")), .decimal)
        XCTAssertEqual(RefinelRendererHelpers.resolveKeyboardTypeKind(.keyword(value: "phone")), .phone)
        XCTAssertEqual(RefinelRendererHelpers.resolveKeyboardTypeKind(.keyword(value: "url")), .url)
        XCTAssertEqual(RefinelRendererHelpers.resolveKeyboardTypeKind(nil), .default)

        XCTAssertEqual(RefinelRendererHelpers.resolveLayoutDirection(.keyword(value: ":rtl")), .rightToLeft)
        XCTAssertEqual(RefinelRendererHelpers.resolveLayoutDirection(.keyword(value: "ltr")), .leftToRight)
        XCTAssertNil(RefinelRendererHelpers.resolveLayoutDirection(nil))
    }

    // MARK: - If Transition Cache & Lazy Stack Guard (M1, M2)

    @MainActor
    func testIfTransitionExitCacheAndLazyStackSuppression() async {
        let forChild = RenderNode(id: "items", kind: "for", children: [RenderNode(id: "row", kind: "text")])
        let bannerChild = RenderNode(id: "banner_card", kind: "box")
        let transitionedIf = RenderNode(
            id: "banner_if",
            kind: "if",
            props: [
                ResolvedProp(name: "transition", value: .keyword(value: "slide-down"), provenance: .literal(source: ":slide-down")),
                ResolvedProp(name: "duration", value: .number(value: 250), provenance: .literal(source: "250"))
            ],
            activeBranch: true,
            children: [bannerChild]
        )

        // Direct transitioned `if` suppresses lazy stack virtualization.
        XCTAssertFalse(
            RefinelRendererHelpers.shouldUseLazyStack(
                stackKind: "vstack",
                scrollAxes: .vertical,
                wraps: false,
                ancestorScrollV: false,
                ancestorScrollH: false,
                children: [transitionedIf, forChild]
            )
        )

        // Client caches last non-empty child when `if` is active and retains it during exit diff.
        let client = RefinelDevClient()
        let initialTree = RenderNode(id: "root", kind: "vstack", children: [transitionedIf])
        let initialSnap = RuntimeSnapshot(
            appName: "TransitionApp",
            screen: "Home",
            tokens: TokensSnapshot(),
            capabilities: [],
            state: ["show": .bool(true)],
            tree: initialTree,
            revision: 1
        )
        await client.handleServerMessage(.snapshot(snapshot: initialSnap, source: "(app ...)"))
        XCTAssertEqual(client.cachedIfChild(for: "banner_if")?.id, "banner_card")

        let hiddenIf = RenderNode(
            id: "banner_if",
            kind: "if",
            props: transitionedIf.props,
            activeBranch: false,
            children: []
        )
        let exitDiff = RenderDiff(
            revision: 2,
            stateChanges: ["show": .bool(false)],
            fullTree: RenderNode(id: "root", kind: "vstack", children: [hiddenIf])
        )
        await client.handleServerMessage(.diff(diff: exitDiff))
        XCTAssertEqual(client.cachedIfChild(for: "banner_if")?.id, "banner_card")

        client.evictCachedIfChild(for: "banner_if")
        XCTAssertNil(client.cachedIfChild(for: "banner_if"))
    }

    // MARK: - New Capabilities (`device/uuid`, `clock/now-ms`)

    @MainActor
    func testDeviceUUIDAndClockNowMsCapabilities() async throws {
        let uuidCap = DeviceUUIDCapability()
        XCTAssertTrue(uuidCap.supports(capability: "device/uuid"))
        XCTAssertFalse(uuidCap.supports(capability: "clock/now-ms"))
        let uuidVal = try await uuidCap.execute(capability: "device/uuid", args: [])
        guard case .string(let uuidStr) = uuidVal else {
            return XCTFail("Expected .string from device/uuid")
        }
        XCTAssertEqual(uuidStr, uuidStr.lowercased())
        XCTAssertEqual(uuidStr.count, 36)
        XCTAssertNotNil(UUID(uuidString: uuidStr))
        let parts = uuidStr.split(separator: "-")
        XCTAssertEqual(parts.map(\.count), [8, 4, 4, 4, 12])
        XCTAssertEqual(parts[2].first, "4")

        let clockCap = ClockNowMsCapability()
        XCTAssertTrue(clockCap.supports(capability: "clock/now-ms"))
        let before = (Date().timeIntervalSince1970 * 1000.0).rounded(.towardZero)
        let clockVal = try await clockCap.execute(capability: "clock/now-ms", args: [])
        let after = (Date().timeIntervalSince1970 * 1000.0).rounded(.towardZero)
        guard case .float(let nowMs) = clockVal else {
            return XCTFail("Expected .float from clock/now-ms")
        }
        XCTAssertGreaterThanOrEqual(nowMs, before - 1.0)
        XCTAssertLessThanOrEqual(nowMs, after + 1.0)

        // End-to-end client dispatch for both real and mock modes.
        let client = RefinelDevClient()
        var outgoing: [ClientMessage] = []
        client.outgoingMessageHandler = { msg in outgoing.append(msg) }

        await client.handleServerMessage(.capabilityRequest(requestId: "u1", capability: "device/uuid", args: []))
        await client.handleServerMessage(.capabilityRequest(requestId: "c1", capability: "clock/now-ms", args: []))
        try? await Task.sleep(for: .milliseconds(20))

        XCTAssertEqual(outgoing.count, 2)
        if case .capabilityResult(let reqID, let ok, let val, let err) = outgoing[0] {
            XCTAssertEqual(reqID, "u1")
            XCTAssertTrue(ok)
            XCTAssertNil(err)
            if case .string(let s)? = val {
                XCTAssertEqual(s.count, 36)
            } else {
                XCTFail("Expected string UUID value")
            }
        } else {
            XCTFail("Expected capabilityResult for device/uuid")
        }
        if case .capabilityResult(let reqID, let ok, let val, let err) = outgoing[1] {
            XCTAssertEqual(reqID, "c1")
            XCTAssertTrue(ok)
            XCTAssertNil(err)
            if case .float(let ms)? = val {
                XCTAssertGreaterThan(ms, 1_500_000_000_000.0)
            } else {
                XCTFail("Expected float epoch ms value")
            }
        } else {
            XCTFail("Expected capabilityResult for clock/now-ms")
        }

        // Mock capabilities
        let mockUUID = MockDeviceUUIDCapability(fixedUUID: "12345678-1234-4123-8123-123456789ABC")
        let mockUUIDResult = try await mockUUID.execute(capability: "device/uuid", args: [])
        XCTAssertEqual(mockUUIDResult, .string("12345678-1234-4123-8123-123456789abc"))

        let mockClock = MockClockNowMsCapability(fixedNowMs: 1_750_000_000_000.0)
        let mockClockResult = try await mockClock.execute(capability: "clock/now-ms", args: [])
        XCTAssertEqual(mockClockResult, .float(1_750_000_000_000.0))
    }

    // MARK: - Phase 2 View Instantiation Smoke Test

    @MainActor
    func testPhase2RendererSmokeInstantiation() {
        let client = RefinelDevClient()
        let root = RenderNode(
            id: "root",
            kind: "vstack",
            props: [
                ResolvedProp(name: "scroll", value: .keyword(value: "vertical"), provenance: .literal(source: ":vertical")),
                ResolvedProp(name: "on-refresh", value: .action(name: "reload"), provenance: .expression(source: "(reload)")),
                ResolvedProp(name: "layout-direction", value: .keyword(value: "rtl"), provenance: .literal(source: ":rtl"))
            ],
            children: [
                RenderNode(
                    id: "flex_row",
                    kind: "hstack",
                    props: [ResolvedProp(name: "gap", value: .number(value: 8), provenance: .literal(source: "8"))],
                    children: [
                        RenderNode(
                            id: "left",
                            kind: "box",
                            props: [
                                ResolvedProp(name: "flex", value: .number(value: 1), provenance: .literal(source: "1")),
                                ResolvedProp(
                                    name: "bg",
                                    value: .radialGradient(stops: [
                                        ResolvedGradientStop(light: "#2563EB", dark: "#60A5FA", position: 0),
                                        ResolvedGradientStop(light: "#7C3AED", dark: "#A78BFA", position: 1)
                                    ]),
                                    provenance: .literal(source: "(radial-gradient ...)")
                                ),
                                ResolvedProp(name: "border", value: .number(value: 2), provenance: .literal(source: "2")),
                                ResolvedProp(name: "border-style", value: .keyword(value: "dashed"), provenance: .literal(source: ":dashed")),
                                ResolvedProp(name: "shadow-blur", value: .number(value: 16), provenance: .literal(source: "16"))
                            ]
                        ),
                        RenderNode(
                            id: "right",
                            kind: "box",
                            props: [ResolvedProp(name: "flex", value: .number(value: 2), provenance: .literal(source: "2"))]
                        )
                    ]
                ),
                RenderNode(
                    id: "main_tabs",
                    kind: "tabs",
                    props: [
                        ResolvedProp(name: "bind", value: .stateBind(stateName: "tab", value: "a"), provenance: .expression(source: "tab")),
                        ResolvedProp(name: "position", value: .keyword(value: "top"), provenance: .literal(source: ":top"))
                    ],
                    children: [
                        RenderNode(
                            id: "tab_a",
                            kind: "tab",
                            props: [
                                ResolvedProp(name: "value", value: .string(value: "a"), provenance: .literal(source: "\"a\"")),
                                ResolvedProp(name: "label", value: .string(value: "Tab A"), provenance: .literal(source: "\"Tab A\""))
                            ],
                            activeBranch: true,
                            children: [RenderNode(id: "tab_a_txt", kind: "text")]
                        )
                    ]
                ),
                RenderNode(
                    id: "radios",
                    kind: "radio-group",
                    props: [
                        ResolvedProp(name: "bind", value: .stateBind(stateName: "choice", value: "One"), provenance: .expression(source: "choice")),
                        ResolvedProp(name: "options", value: .stringList(values: ["One", "Two"]), provenance: .literal(source: "(list \"One\" \"Two\")"))
                    ]
                ),
                RenderNode(
                    id: "section",
                    kind: "disclosure",
                    props: [
                        ResolvedProp(name: "bind", value: .stateBind(stateName: "open", value: "true"), provenance: .expression(source: "open")),
                        ResolvedProp(name: "label", value: .string(value: "More"), provenance: .literal(source: "\"More\""))
                    ],
                    children: [RenderNode(id: "disc_txt", kind: "text")]
                ),
                RenderNode(
                    id: "sheet_overlay",
                    kind: "sheet",
                    props: [ResolvedProp(name: "bind", value: .stateBind(stateName: "show-sheet", value: "false"), provenance: .expression(source: "show-sheet"))],
                    children: [RenderNode(id: "sheet_txt", kind: "text")]
                ),
                RenderNode(
                    id: "dialog_overlay",
                    kind: "dialog",
                    props: [ResolvedProp(name: "bind", value: .stateBind(stateName: "show-dialog", value: "false"), provenance: .expression(source: "show-dialog"))],
                    children: [RenderNode(id: "dialog_txt", kind: "text")]
                )
            ]
        )

        let renderer = RefinelNodeRenderer(node: root, client: client, isRoot: true)
        _ = renderer.body
    }

    // MARK: - Flex Child Main-Axis Fill (Bug 2)

    func testPositiveFlexSetsMainAxisFillOnlyOnMatchingAxisAndNonRoot() {
        let flexProps: [String: ResolvedPropValue] = ["flex": .number(value: 2)]

        // Horizontal flex parent sets widthFill only (not cross-axis heightFill).
        let horizontal = RefinelRendererHelpers.resolvedAxisFill(
            props: flexProps,
            isRoot: false,
            parentFlexAxis: .horizontal
        )
        XCTAssertTrue(horizontal.widthFill)
        XCTAssertFalse(horizontal.heightFill)
        XCTAssertTrue(horizontal.flexFillW)
        XCTAssertFalse(horizontal.flexFillH)

        // Vertical flex parent sets heightFill only (not cross-axis widthFill).
        let vertical = RefinelRendererHelpers.resolvedAxisFill(
            props: flexProps,
            isRoot: false,
            parentFlexAxis: .vertical
        )
        XCTAssertFalse(vertical.widthFill)
        XCTAssertTrue(vertical.heightFill)
        XCTAssertFalse(vertical.flexFillW)
        XCTAssertTrue(vertical.flexFillH)

        // Non-flex parent does not trigger flex fill on either axis.
        let noParentFlex = RefinelRendererHelpers.resolvedAxisFill(
            props: flexProps,
            isRoot: false,
            parentFlexAxis: nil
        )
        XCTAssertFalse(noParentFlex.widthFill)
        XCTAssertFalse(noParentFlex.heightFill)

        // Root node never enables flex fill (root uses its own full-viewport frame).
        let rootHorizontal = RefinelRendererHelpers.resolvedAxisFill(
            props: flexProps,
            isRoot: true,
            parentFlexAxis: .horizontal
        )
        XCTAssertFalse(rootHorizontal.widthFill)
        XCTAssertFalse(rootHorizontal.heightFill)
        let rootVertical = RefinelRendererHelpers.resolvedAxisFill(
            props: flexProps,
            isRoot: true,
            parentFlexAxis: .vertical
        )
        XCTAssertFalse(rootVertical.widthFill)
        XCTAssertFalse(rootVertical.heightFill)

        // Zero, negative, and non-finite `:flex` values do not enable flex fill.
        for badFlex in [0.0, -1.0, Double.nan, Double.infinity] {
            let res = RefinelRendererHelpers.resolvedAxisFill(
                props: ["flex": .number(value: badFlex)],
                isRoot: false,
                parentFlexAxis: .horizontal
            )
            XCTAssertFalse(res.widthFill)
            XCTAssertFalse(res.heightFill)
        }

        // Explicit fixed width/height without `:flex` inside a flex stack stays non-fill.
        let fixedInFlex = RefinelRendererHelpers.resolvedAxisFill(
            props: ["width": .number(value: 120), "height": .number(value: 44)],
            isRoot: false,
            parentFlexAxis: .horizontal
        )
        XCTAssertFalse(fixedInFlex.widthFill)
        XCTAssertFalse(fixedInFlex.heightFill)

        // Explicit cross-axis `:fill` composes cleanly with main-axis `:flex`.
        let crossFill = RefinelRendererHelpers.resolvedAxisFill(
            props: ["flex": .number(value: 1), "height": .keyword(value: "fill")],
            isRoot: false,
            parentFlexAxis: .horizontal
        )
        XCTAssertTrue(crossFill.widthFill)
        XCTAssertTrue(crossFill.heightFill)

        // Containers with defaultFillWidth (grid/tabs/disclosure) respect explicit width while honoring vertical flex.
        let verticalDefaultFill = RefinelRendererHelpers.resolvedAxisFill(
            props: ["flex": .number(value: 1)],
            isRoot: false,
            parentFlexAxis: .vertical,
            defaultFillWidth: true
        )
        XCTAssertTrue(verticalDefaultFill.widthFill)
        XCTAssertTrue(verticalDefaultFill.heightFill)

        let verticalExplicitW = RefinelRendererHelpers.resolvedAxisFill(
            props: ["flex": .number(value: 1), "width": .number(value: 280)],
            isRoot: false,
            parentFlexAxis: .vertical,
            defaultFillWidth: true
        )
        XCTAssertFalse(verticalExplicitW.widthFill)
        XCTAssertTrue(verticalExplicitW.heightFill)
    }

    // MARK: - Hybrid Native-Container + Primitive-Children Helpers

    func testSafeTabBindingValueFallback() {
        func makeTab(id: String, value: String, disabled: Bool = false) -> RenderNode {
            var props: [ResolvedProp] = [
                ResolvedProp(name: "value", value: .string(value: value), provenance: .literal(source: "\"\(value)\"")),
                ResolvedProp(name: "label", value: .string(value: value.capitalized), provenance: .literal(source: "\"\(value)\""))
            ]
            if disabled {
                props.append(ResolvedProp(name: "disabled", value: .bool(value: true), provenance: .literal(source: "true")))
            }
            return RenderNode(id: id, kind: "tab", props: props)
        }

        let tabs = [
            makeTab(id: "t0", value: "overview", disabled: true),
            makeTab(id: "t1", value: "details", disabled: false),
            makeTab(id: "t2", value: "settings", disabled: false)
        ]

        XCTAssertEqual(RefinelRendererHelpers.resolveSafeTabBindingValue(tabs: tabs, boundValue: "settings"), "settings")
        XCTAssertEqual(RefinelRendererHelpers.resolveSafeTabBindingValue(tabs: tabs, boundValue: "missing"), "details")
        XCTAssertEqual(RefinelRendererHelpers.resolveSafeTabBindingValue(tabs: [], boundValue: "keep"), "keep")

        let allDisabled = [makeTab(id: "d0", value: "a", disabled: true)]
        XCTAssertEqual(RefinelRendererHelpers.resolveSafeTabBindingValue(tabs: allDisabled, boundValue: "missing"), "a")
    }

    func testOptionAndSegmentedHybridDetection() {
        let textOnly = RenderNode(
            id: "o1",
            kind: "option",
            props: [
                ResolvedProp(name: "value", value: .string(value: "day"), provenance: .literal(source: "\"day\"")),
                ResolvedProp(name: "label", value: .string(value: "Day"), provenance: .literal(source: "\"Day\""))
            ]
        )
        let iconOnly = RenderNode(
            id: "o2",
            kind: "option",
            props: [
                ResolvedProp(name: "value", value: .string(value: "sun"), provenance: .literal(source: "\"sun\"")),
                ResolvedProp(name: "icon", value: .keyword(value: "sun"), provenance: .literal(source: ":icon/sun"))
            ]
        )
        let labelAndIcon = RenderNode(
            id: "o3",
            kind: "option",
            props: [
                ResolvedProp(name: "value", value: .string(value: "both"), provenance: .literal(source: "\"both\"")),
                ResolvedProp(name: "label", value: .string(value: "Both"), provenance: .literal(source: "\"Both\"")),
                ResolvedProp(name: "icon", value: .keyword(value: "star"), provenance: .literal(source: ":icon/star"))
            ]
        )
        let richChild = RenderNode(
            id: "o4",
            kind: "option",
            props: [
                ResolvedProp(name: "value", value: .string(value: "pro"), provenance: .literal(source: "\"pro\""))
            ],
            children: [RenderNode(id: "o4_t", kind: "text")]
        )

        let parent = RenderNode(id: "seg", kind: "segmented", children: [textOnly, iconOnly, RenderNode(id: "alert_x", kind: "alert")])
        XCTAssertEqual(RefinelRendererHelpers.resolveOptionNodes(parent).map(\.id), ["o1", "o2"])
        XCTAssertFalse(RefinelRendererHelpers.hasRichOptions([textOnly, iconOnly]))
        XCTAssertFalse(RefinelRendererHelpers.segmentedNeedsHybrid([textOnly, iconOnly]))
        XCTAssertFalse(RefinelRendererHelpers.hasRichOptions([labelAndIcon]))
        XCTAssertTrue(RefinelRendererHelpers.segmentedNeedsHybrid([textOnly, labelAndIcon]))
        XCTAssertTrue(RefinelRendererHelpers.hasRichOptions([textOnly, richChild]))
        XCTAssertTrue(RefinelRendererHelpers.segmentedNeedsHybrid([textOnly, richChild]))
    }

    func testDisclosureHeaderSplittingAndCircularArcBorders() {
        let header = RenderNode(id: "faq_hdr", kind: "disclosure-header", children: [RenderNode(id: "faq_t", kind: "text")])
        let body1 = RenderNode(id: "faq_b1", kind: "text")
        let overlay = RenderNode(id: "faq_alert", kind: "alert")
        let body2 = RenderNode(id: "faq_b2", kind: "box")

        let split = RefinelRendererHelpers.splitDisclosureChildren([header, overlay, body1, body2])
        XCTAssertEqual(split.header?.id, "faq_hdr")
        XCTAssertEqual(split.body.map(\.id), ["faq_b1", "faq_b2"])

        let noHeader = RefinelRendererHelpers.splitDisclosureChildren([body1, body2])
        XCTAssertNil(noHeader.header)
        XCTAssertEqual(noHeader.body.map(\.id), ["faq_b1", "faq_b2"])

        // Circular partial borders (decomposed spinner arc).
        let circleCorners = RefinelCornerRadii(topLeading: 999, topTrailing: 999, bottomTrailing: 999, bottomLeading: 999)
        let cardCorners = RefinelCornerRadii(topLeading: 8, topTrailing: 8, bottomTrailing: 8, bottomLeading: 8)
        XCTAssertTrue(RefinelRendererHelpers.isCircularCornerRadii(corners: circleCorners, size: CGSize(width: 24, height: 24)))
        XCTAssertFalse(RefinelRendererHelpers.isCircularCornerRadii(corners: cardCorners, size: CGSize(width: 120, height: 40)))

        let spinnerArc = RefinelEdgeBorders(top: 3, right: 3, bottom: 0, left: 0)
        XCTAssertEqual(
            RefinelRendererHelpers.circularArcSegments(borders: spinnerArc),
            [RefinelRendererHelpers.CircularArcSegment(startDegrees: -135, endDegrees: 45, width: 3)]
        )

        let wrapArc = RefinelEdgeBorders(top: 2, right: 0, bottom: 0, left: 2)
        XCTAssertEqual(
            RefinelRendererHelpers.circularArcSegments(borders: wrapArc),
            [RefinelRendererHelpers.CircularArcSegment(startDegrees: 135, endDegrees: 315, width: 2)]
        )

        let splitWidths = RefinelEdgeBorders(top: 2, right: 4, bottom: 0, left: 0)
        XCTAssertEqual(RefinelRendererHelpers.circularArcSegments(borders: splitWidths).count, 2)
    }

    @MainActor
    func testHybridControlsAndRichChildrenSmokeInstantiation() {
        let client = RefinelDevClient()
        let labelRow = RenderNode(
            id: "lbl_row",
            kind: "hstack",
            children: [RenderNode(id: "lbl_t", kind: "text")]
        )
        let root = RenderNode(
            id: "hybrid_root",
            kind: "vstack",
            children: [
                RenderNode(
                    id: "tabs_top_nested",
                    kind: "tabs",
                    props: [
                        ResolvedProp(name: "bind", value: .stateBind(stateName: "tab", value: "a"), provenance: .expression(source: "tab")),
                        ResolvedProp(name: "position", value: .keyword(value: "top"), provenance: .literal(source: ":top"))
                    ],
                    children: [
                        RenderNode(
                            id: "ht_a",
                            kind: "tab",
                            props: [
                                ResolvedProp(name: "value", value: .string(value: "a"), provenance: .literal(source: "\"a\"")),
                                ResolvedProp(name: "label", value: .string(value: "A"), provenance: .literal(source: "\"A\"")),
                                ResolvedProp(name: "icon", value: .keyword(value: "house"), provenance: .literal(source: ":icon/house"))
                            ],
                            children: [RenderNode(id: "ht_a_body", kind: "text")]
                        ),
                        RenderNode(
                            id: "ht_b",
                            kind: "tab",
                            props: [
                                ResolvedProp(name: "value", value: .string(value: "b"), provenance: .literal(source: "\"b\"")),
                                ResolvedProp(name: "label", value: .string(value: "B"), provenance: .literal(source: "\"B\"")),
                                ResolvedProp(name: "disabled", value: .bool(value: true), provenance: .literal(source: "true"))
                            ],
                            children: [RenderNode(id: "ht_b_body", kind: "text")]
                        )
                    ]
                ),
                RenderNode(
                    id: "tabs_bottom_explicit_h",
                    kind: "tabs",
                    props: [
                        ResolvedProp(name: "bind", value: .stateBind(stateName: "tab", value: "a"), provenance: .expression(source: "tab")),
                        ResolvedProp(name: "position", value: .keyword(value: "bottom"), provenance: .literal(source: ":bottom")),
                        ResolvedProp(name: "height", value: .number(value: 200), provenance: .literal(source: "200"))
                    ],
                    children: [
                        RenderNode(
                            id: "hb_a",
                            kind: "tab",
                            props: [
                                ResolvedProp(name: "value", value: .string(value: "a"), provenance: .literal(source: "\"a\"")),
                                ResolvedProp(name: "label", value: .string(value: "A"), provenance: .literal(source: "\"A\""))
                            ],
                            children: [RenderNode(id: "hb_a_body", kind: "text")]
                        )
                    ]
                ),
                RenderNode(
                    id: "disc_rich",
                    kind: "disclosure",
                    props: [ResolvedProp(name: "bind", value: .stateBind(stateName: "open", value: "true"), provenance: .expression(source: "open"))],
                    children: [
                        RenderNode(id: "disc_hdr", kind: "disclosure-header", children: [RenderNode(id: "dh_t", kind: "text")]),
                        RenderNode(id: "disc_body", kind: "text")
                    ]
                ),
                RenderNode(
                    id: "tog_rich",
                    kind: "toggle",
                    props: [ResolvedProp(name: "bind", value: .stateBind(stateName: "on", value: "true"), provenance: .expression(source: "on"))],
                    children: [labelRow]
                ),
                RenderNode(
                    id: "chk_rich",
                    kind: "checkbox",
                    props: [ResolvedProp(name: "bind", value: .stateBind(stateName: "ok", value: "false"), provenance: .expression(source: "ok"))],
                    children: [RenderNode(id: "chk_t", kind: "text")]
                ),
                RenderNode(
                    id: "stp_rich",
                    kind: "stepper",
                    props: [
                        ResolvedProp(name: "bind", value: .stateBind(stateName: "qty", value: "2"), provenance: .expression(source: "qty")),
                        ResolvedProp(name: "min", value: .number(value: 0), provenance: .literal(source: "0")),
                        ResolvedProp(name: "max", value: .number(value: 10), provenance: .literal(source: "10"))
                    ],
                    children: [RenderNode(id: "stp_t", kind: "text")]
                ),
                RenderNode(
                    id: "lnk_rich",
                    kind: "link",
                    props: [ResolvedProp(name: "url", value: .string(value: "https://example.com"), provenance: .literal(source: "\"https://example.com\""))],
                    children: [RenderNode(id: "lnk_t", kind: "text")]
                ),
                RenderNode(
                    id: "seg_hybrid",
                    kind: "segmented",
                    props: [ResolvedProp(name: "bind", value: .stateBind(stateName: "view", value: "grid"), provenance: .expression(source: "view"))],
                    children: [
                        RenderNode(
                            id: "so1",
                            kind: "option",
                            props: [
                                ResolvedProp(name: "value", value: .string(value: "grid"), provenance: .literal(source: "\"grid\"")),
                                ResolvedProp(name: "label", value: .string(value: "Grid"), provenance: .literal(source: "\"Grid\"")),
                                ResolvedProp(name: "icon", value: .keyword(value: "star"), provenance: .literal(source: ":icon/star"))
                            ]
                        ),
                        RenderNode(
                            id: "so2",
                            kind: "option",
                            props: [ResolvedProp(name: "value", value: .string(value: "custom"), provenance: .literal(source: "\"custom\""))],
                            children: [RenderNode(id: "so2_t", kind: "text")]
                        )
                    ]
                ),
                RenderNode(
                    id: "rg_rich",
                    kind: "radio-group",
                    props: [ResolvedProp(name: "bind", value: .stateBind(stateName: "plan", value: "pro"), provenance: .expression(source: "plan"))],
                    children: [
                        RenderNode(
                            id: "ro1",
                            kind: "option",
                            props: [
                                ResolvedProp(name: "value", value: .string(value: "free"), provenance: .literal(source: "\"free\"")),
                                ResolvedProp(name: "label", value: .string(value: "Free"), provenance: .literal(source: "\"Free\""))
                            ]
                        ),
                        RenderNode(
                            id: "ro2",
                            kind: "option",
                            props: [ResolvedProp(name: "value", value: .string(value: "pro"), provenance: .literal(source: "\"pro\""))],
                            children: [RenderNode(id: "ro2_t", kind: "text")]
                        )
                    ]
                ),
                RenderNode(
                    id: "rg_plain_h",
                    kind: "radio-group",
                    props: [
                        ResolvedProp(name: "bind", value: .stateBind(stateName: "dir", value: "a"), provenance: .expression(source: "dir")),
                        ResolvedProp(name: "direction", value: .keyword(value: "horizontal"), provenance: .literal(source: ":horizontal"))
                    ],
                    children: [
                        RenderNode(
                            id: "rh1",
                            kind: "option",
                            props: [
                                ResolvedProp(name: "value", value: .string(value: "a"), provenance: .literal(source: "\"a\"")),
                                ResolvedProp(name: "label", value: .string(value: "A"), provenance: .literal(source: "\"A\"")),
                                ResolvedProp(name: "disabled", value: .bool(value: true), provenance: .literal(source: "true"))
                            ]
                        )
                    ]
                ),
                RenderNode(
                    id: "sel_rich",
                    kind: "select",
                    props: [ResolvedProp(name: "bind", value: .stateBind(stateName: "tier", value: "pro"), provenance: .expression(source: "tier"))],
                    children: [
                        RenderNode(
                            id: "selo1",
                            kind: "option",
                            props: [
                                ResolvedProp(name: "value", value: .string(value: "free"), provenance: .literal(source: "\"free\"")),
                                ResolvedProp(name: "label", value: .string(value: "Free"), provenance: .literal(source: "\"Free\"")),
                                ResolvedProp(name: "disabled", value: .bool(value: true), provenance: .literal(source: "true"))
                            ]
                        ),
                        RenderNode(
                            id: "selo2",
                            kind: "option",
                            props: [ResolvedProp(name: "value", value: .string(value: "pro"), provenance: .literal(source: "\"pro\""))],
                            children: [RenderNode(id: "selo2_t", kind: "text")]
                        )
                    ]
                ),
                RenderNode(
                    id: "decomposed_spinner",
                    kind: "zstack",
                    children: [
                        RenderNode(
                            id: "sp_track",
                            kind: "box",
                            props: [
                                ResolvedProp(name: "width", value: .number(value: 24), provenance: .literal(source: "24")),
                                ResolvedProp(name: "height", value: .number(value: 24), provenance: .literal(source: "24")),
                                ResolvedProp(name: "radius", value: .number(value: 999), provenance: .literal(source: "999")),
                                ResolvedProp(name: "border", value: .number(value: 3), provenance: .literal(source: "3"))
                            ]
                        ),
                        RenderNode(
                            id: "sp_arc",
                            kind: "box",
                            props: [
                                ResolvedProp(name: "width", value: .number(value: 24), provenance: .literal(source: "24")),
                                ResolvedProp(name: "height", value: .number(value: 24), provenance: .literal(source: "24")),
                                ResolvedProp(name: "radius", value: .number(value: 999), provenance: .literal(source: "999")),
                                ResolvedProp(name: "border", value: .number(value: 0), provenance: .literal(source: "0")),
                                ResolvedProp(name: "border-top", value: .number(value: 3), provenance: .literal(source: "3")),
                                ResolvedProp(name: "border-right", value: .number(value: 3), provenance: .literal(source: "3"))
                            ]
                        )
                    ]
                )
            ]
        )

        let renderer = RefinelNodeRenderer(node: root, client: client, isRoot: true)
        _ = renderer.body
    }
}
