import SwiftUI
import XCTest
@testable import RefinelDevKit

final class RefinelWave2Tests: XCTestCase {
    func testLazyStackDecisionAndAncestorScrollGuard() {
        let forChild = RenderNode(
            id: "loop1",
            kind: "for",
            props: [],
            children: [RenderNode(id: "item-1", kind: "text", props: [], children: [])]
        )
        let staticChild = RenderNode(id: "hdr", kind: "text", props: [], children: [])

        XCTAssertTrue(
            RefinelRendererHelpers.shouldUseLazyStack(
                stackKind: "vstack",
                scrollAxes: .vertical,
                wraps: false,
                ancestorScrollV: false,
                ancestorScrollH: false,
                children: [staticChild, forChild]
            )
        )
        // Nested vertical scroll falls back to eager VStack.
        XCTAssertFalse(
            RefinelRendererHelpers.shouldUseLazyStack(
                stackKind: "vstack",
                scrollAxes: .vertical,
                wraps: false,
                ancestorScrollV: true,
                ancestorScrollH: false,
                children: [forChild]
            )
        )
        // Orthogonal horizontal ancestor scroll still allows vertical lazy stack.
        XCTAssertTrue(
            RefinelRendererHelpers.shouldUseLazyStack(
                stackKind: "vstack",
                scrollAxes: .vertical,
                wraps: false,
                ancestorScrollV: false,
                ancestorScrollH: true,
                children: [forChild]
            )
        )
        // Both axes stays eager.
        XCTAssertFalse(
            RefinelRendererHelpers.shouldUseLazyStack(
                stackKind: "vstack",
                scrollAxes: [.horizontal, .vertical],
                wraps: false,
                ancestorScrollV: false,
                ancestorScrollH: false,
                children: [forChild]
            )
        )
        // HStack lazy row honors wrap and ancestorScrollH.
        XCTAssertTrue(
            RefinelRendererHelpers.shouldUseLazyStack(
                stackKind: "hstack",
                scrollAxes: .horizontal,
                wraps: false,
                ancestorScrollV: false,
                ancestorScrollH: false,
                children: [forChild]
            )
        )
        XCTAssertFalse(
            RefinelRendererHelpers.shouldUseLazyStack(
                stackKind: "hstack",
                scrollAxes: .horizontal,
                wraps: true,
                ancestorScrollV: false,
                ancestorScrollH: false,
                children: [forChild]
            )
        )
        XCTAssertFalse(
            RefinelRendererHelpers.shouldUseLazyStack(
                stackKind: "hstack",
                scrollAxes: .horizontal,
                wraps: false,
                ancestorScrollV: false,
                ancestorScrollH: true,
                children: [forChild]
            )
        )
        // No direct `for` child stays eager.
        XCTAssertFalse(
            RefinelRendererHelpers.shouldUseLazyStack(
                stackKind: "vstack",
                scrollAxes: .vertical,
                wraps: false,
                ancestorScrollV: false,
                ancestorScrollH: false,
                children: [staticChild]
            )
        )
    }

    func testAlertNodesAreFilteredFromContainerChildrenAndCollectedForOverlay() {
        let alert = RenderNode(id: "confirm-alert", kind: "alert", props: [], children: [])
        let title = RenderNode(id: "title", kind: "text", props: [], children: [])
        let root = RenderNode(id: "root", kind: "vstack", props: [], children: [title, alert])

        XCTAssertEqual(RefinelRendererHelpers.filterNonAlertChildren(root.children).map(\.id), ["title"])
        XCTAssertEqual(RefinelRendererHelpers.collectAlertNodes(root).map(\.id), ["confirm-alert"])
    }

    func testFourSidedPaddingAndMarginPrecedence() {
        let props: [String: ResolvedPropValue] = [
            "padding": .number(value: 8),
            "padding-x": .number(value: 16),
            "padding-left": .number(value: 24),
            "padding-bottom": .number(value: 12),
            "margin": .number(value: 4),
            "margin-y": .number(value: 10),
            "margin-top": .number(value: 20)
        ]
        let pad = RefinelRendererHelpers.resolvedPaddingEdges(props)
        XCTAssertEqual(pad, RefinelSpacingInsets(top: 8, right: 16, bottom: 12, left: 24))

        let margin = RefinelRendererHelpers.resolvedMarginEdges(props)
        XCTAssertEqual(margin, RefinelSpacingInsets(top: 20, right: 4, bottom: 10, left: 4))
    }

    func testStepperFormattingAndISODateRoundTrip() throws {
        XCTAssertEqual(RefinelRendererHelpers.formatStepperValue(5.0, isInt: true), "5")
        XCTAssertEqual(RefinelRendererHelpers.formatStepperValue(2.5, isInt: false), "2.5")

        let parsed = try XCTUnwrap(RefinelRendererHelpers.parseISODate("2026-04-15"))
        XCTAssertEqual(RefinelRendererHelpers.formatISODate(parsed), "2026-04-15")
        XCTAssertNil(RefinelRendererHelpers.parseISODate("not-a-date"))
    }

    func testScaleInPresetAndScaleRotateKeyframes() throws {
        let scaleIn = try XCTUnwrap(RefinelAnimationSpec(animate: ":scale-in"))
        XCTAssertEqual(scaleIn.preset, .scaleIn)
        let start = scaleIn.evaluate(elapsedMs: 0)
        XCTAssertEqual(start.opacity, 0.0, accuracy: 1e-6)
        XCTAssertEqual(start.scale, 0.92, accuracy: 1e-6)
        let end = scaleIn.evaluate(elapsedMs: 1000)
        XCTAssertEqual(end.opacity, 1.0, accuracy: 1e-6)
        XCTAssertEqual(end.scale, 1.0, accuracy: 1e-6)

        let custom = try XCTUnwrap(
            RefinelAnimationSpec(
                animate: ":custom",
                keyframes: "0% opacity=50 scale=0.5 rotate=-45deg; 100% opacity=100 scale=1.5 rotate=45deg",
                durationMs: 100,
                easing: ":linear"
            )
        )
        let mid = custom.evaluate(elapsedMs: 50)
        XCTAssertEqual(mid.opacity, 0.75, accuracy: 1e-6)
        XCTAssertEqual(mid.scale, 1.0, accuracy: 1e-6)
        XCTAssertEqual(mid.rotationDeg, 0.0, accuracy: 1e-6)
    }

    @MainActor
    func testZIndexResolutionWithDirectPropsAndPreviewOverrides() {
        XCTAssertEqual(RefinelRendererHelpers.resolvedZIndex(["z-index": .number(value: 2)]), 2)
        XCTAssertEqual(RefinelRendererHelpers.resolvedZIndex(["z-index": .number(value: -1.5)]), -1.5)
        XCTAssertEqual(RefinelRendererHelpers.resolvedZIndex(["z-index": .number(value: .nan)]), 0)
        XCTAssertEqual(RefinelRendererHelpers.resolvedZIndex([:]), 0)

        let client = RefinelDevClient()
        let zTop = RenderNode(
            id: "z_top",
            kind: "box",
            props: [
                ResolvedProp(
                    name: "z-index",
                    value: .number(value: 2),
                    provenance: .literal(source: "2")
                )
            ],
            children: []
        )
        let zBack = RenderNode(
            id: "z_back",
            kind: "box",
            props: [
                ResolvedProp(
                    name: "z-index",
                    value: .number(value: 1),
                    provenance: .literal(source: "1")
                )
            ],
            children: []
        )
        XCTAssertEqual(RefinelRendererHelpers.resolvedZIndex(client.effectiveProps(for: zTop)), 2)
        XCTAssertEqual(RefinelRendererHelpers.resolvedZIndex(client.effectiveProps(for: zBack)), 1)

        // Preview patch overriding z-index is picked up immediately.
        client.remotePreviewOverrides.nodeOverrides["z_back"] = ["z-index": .number(value: 5)]
        XCTAssertEqual(RefinelRendererHelpers.resolvedZIndex(client.effectiveProps(for: zBack)), 5)
    }

    @MainActor
    func testStorageAndURLCapabilitiesFollowContract() async throws {
        let storage = MockStorageCapability()
        let empty = try await storage.execute(capability: "storage/get", args: [.string("k")])
        XCTAssertEqual(empty, .option(nil))

        _ = try await storage.execute(capability: "storage/set", args: [.string("k"), .string("v")])
        let stored = try await storage.execute(capability: "storage/get", args: [.string("k")])
        XCTAssertEqual(stored, .option(.string("v")))

        _ = try await storage.execute(capability: "storage/remove", args: [.string("k")])
        let removed = try await storage.execute(capability: "storage/get", args: [.string("k")])
        XCTAssertEqual(removed, .option(nil))

        let urlOpen = MockURLOpenCapability()
        XCTAssertTrue(isAllowedExternalURL("https://refinel.dev"))
        XCTAssertTrue(isAllowedExternalURL("mailto:hi@refinel.dev"))
        XCTAssertTrue(isAllowedExternalURL("tel:+1234567"))
        XCTAssertFalse(isAllowedExternalURL("javascript:alert(1)"))
        XCTAssertFalse(isAllowedExternalURL("file:///etc/passwd"))

        let ok = try await urlOpen.execute(capability: "url/open", args: [.string("https://refinel.dev")])
        let blocked = try await urlOpen.execute(capability: "url/open", args: [.string("javascript:alert(1)")])
        XCTAssertEqual(ok, .bool(true))
        XCTAssertEqual(blocked, .bool(false))
        XCTAssertEqual(urlOpen.openedURLs, ["https://refinel.dev"])
    }
}
