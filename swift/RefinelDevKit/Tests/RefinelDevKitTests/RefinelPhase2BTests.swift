import Foundation
import SwiftUI
import XCTest
@testable import RefinelDevKit

final class RefinelPhase2BTests: XCTestCase {
    private let encoder = JSONEncoder()
    private let decoder = JSONDecoder()

    // MARK: - 1. clip, offset-x, offset-y

    func testClipAndOffsetHelpers() {
        XCTAssertFalse(RefinelRendererHelpers.isClipEnabled([:]))
        XCTAssertFalse(RefinelRendererHelpers.isClipEnabled(["clip": .bool(value: false)]))
        XCTAssertTrue(RefinelRendererHelpers.isClipEnabled(["clip": .bool(value: true)]))

        XCTAssertEqual(RefinelRendererHelpers.resolvedOffset([:]), .zero)
        XCTAssertEqual(
            RefinelRendererHelpers.resolvedOffset([
                "offset-x": .number(value: 12),
                "offset-y": .number(value: -8)
            ]),
            CGSize(width: 12, height: -8)
        )
        XCTAssertEqual(
            RefinelRendererHelpers.resolvedOffset(["offset-x": .number(value: 5)]),
            CGSize(width: 5, height: 0)
        )
    }

    // MARK: - 2. icon node & vector shapes protocol decoding

    func testIconPropDecodingWithAndWithoutShapes() throws {
        let withShapesJSON = """
        {
            "type": "icon",
            "name": "star",
            "shapes": [
                { "d": "M 12 2 L 15 9 L 22 9 L 16 14 L 18 21 L 12 17 L 6 21 L 8 14 L 2 9 L 9 9 Z", "filled": false },
                { "d": "M 12 10 L 13 12 L 12 14 L 11 12 Z", "filled": true }
            ]
        }
        """
        let decoded = try decoder.decode(ResolvedPropValue.self, from: Data(withShapesJSON.utf8))
        guard case .icon(let name, let shapes) = decoded else {
            return XCTFail("Expected .icon case")
        }
        XCTAssertEqual(name, "star")
        XCTAssertEqual(shapes.count, 2)
        XCTAssertFalse(shapes[0].filled)
        XCTAssertTrue(shapes[1].filled)

        // Round-trip preserves shapes.
        let reencoded = try encoder.encode(decoded)
        let roundTripped = try decoder.decode(ResolvedPropValue.self, from: reencoded)
        XCTAssertEqual(roundTripped, decoded)

        // Backward-compat: omitting `shapes` decodes to empty array and omits on re-encode.
        let legacyJSON = """
        { "type": "icon", "name": "copy" }
        """
        let legacyDecoded = try decoder.decode(ResolvedPropValue.self, from: Data(legacyJSON.utf8))
        XCTAssertEqual(legacyDecoded, .icon(name: "copy"))
        let legacyEncoded = try encoder.encode(legacyDecoded)
        let jsonObj = try XCTUnwrap(try JSONSerialization.jsonObject(with: legacyEncoded) as? [String: Any])
        XCTAssertNil(jsonObj["shapes"])

        // Filled omitted defaults to false.
        let shapeNoFilled = try decoder.decode(ResolvedIconShape.self, from: Data(#"{"d":"M 0 0 L 10 10"}"#.utf8))
        XCTAssertEqual(shapeNoFilled, ResolvedIconShape(d: "M 0 0 L 10 10", filled: false))
    }

    func testSVGPathParserHandlesMLCZ() {
        let path = RefinelSVGPathParser.parse("M 2 3 L 10 3 C 15 3 15 10 10 10 L 2 10 Z")
        XCTAssertFalse(path.isEmpty)
        let bounds = path.boundingRect
        XCTAssertGreaterThan(bounds.width, 8)
        XCTAssertGreaterThan(bounds.height, 6)

        XCTAssertTrue(RefinelSVGPathParser.parse("").isEmpty)
    }

    func testSegmentedNeedsHybridRecognizesIconProp() {
        let opt = RenderNode(
            id: "o1",
            kind: "option",
            props: [
                ResolvedProp(name: "value", value: .string(value: "a"), provenance: .literal(source: "\"a\"")),
                ResolvedProp(name: "label", value: .string(value: "Alpha"), provenance: .literal(source: "\"Alpha\"")),
                ResolvedProp(name: "icon", value: .icon(name: "star", shapes: [ResolvedIconShape(d: "M 0 0 L 24 24", filled: false)]), provenance: .literal(source: ":icon/star"))
            ]
        )
        XCTAssertTrue(RefinelRendererHelpers.segmentedNeedsHybrid([opt]))
    }

    // MARK: - 3. shadow-spread

    func testHasStructuredShadowIncludesSpread() {
        XCTAssertFalse(RefinelRendererHelpers.hasStructuredShadow([:]))
        XCTAssertFalse(RefinelRendererHelpers.hasStructuredShadow(["shadow": .number(value: 20)]))
        XCTAssertTrue(RefinelRendererHelpers.hasStructuredShadow(["shadow-spread": .number(value: 4)]))
        XCTAssertTrue(RefinelRendererHelpers.hasStructuredShadow(["shadow-spread": .number(value: -2)]))
    }

    // MARK: - 4. transition-duration & transition-easing

    func testResolveTransitionAnimation() {
        XCTAssertNil(RefinelRendererHelpers.resolveTransitionAnimation(props: [:]))
        XCTAssertNil(RefinelRendererHelpers.resolveTransitionAnimation(props: ["transition-duration": .number(value: 0)]))
        XCTAssertNil(RefinelRendererHelpers.resolveTransitionAnimation(props: ["transition-duration": .number(value: -100)]))

        XCTAssertNotNil(RefinelRendererHelpers.resolveTransitionAnimation(props: ["transition-duration": .number(value: 250)]))
        XCTAssertEqual(
            RefinelRendererHelpers.resolveTransitionAnimation(props: [
                "transition-duration": .number(value: 200),
                "transition-easing": .keyword(value: "linear")
            ]),
            .linear(duration: 0.2)
        )
        XCTAssertNotNil(RefinelRendererHelpers.resolveTransitionAnimation(props: [
            "transition-duration": .number(value: 300),
            "transition-easing": .keyword(value: "spring")
        ]))
        XCTAssertNotNil(RefinelRendererHelpers.resolveTransitionAnimation(props: [
            "transition-duration": .number(value: 300),
            "transition-easing": .string(value: "cubic-bezier(0.25, 0.1, 0.25, 1)")
        ]))
    }

    // MARK: - 6. text-transform

    func testApplyTextTransformMatchesCoreRules() {
        XCTAssertEqual(refinelApplyTextTransform("Hello World", "none"), "Hello World")
        XCTAssertEqual(refinelApplyTextTransform("Hello World", ":none"), "Hello World")
        XCTAssertEqual(refinelApplyTextTransform("Hello World", "uppercase"), "HELLO WORLD")
        XCTAssertEqual(refinelApplyTextTransform("Hello World", ":LOWERCASE"), "hello world")
        XCTAssertEqual(refinelApplyTextTransform("hello world", "capitalize"), "Hello World")
        // Apostrophes are NOT word boundaries (matches refinel_core::apply_text_transform).
        XCTAssertEqual(refinelApplyTextTransform("hello's world", "capitalize"), "Hello's World")
        XCTAssertEqual(refinelApplyTextTransform("don't stop", "capitalize"), "Don't Stop")
        XCTAssertEqual(refinelApplyTextTransform("DON'T STOP", "capitalize"), "DON'T STOP")
        // Hyphens and spaces ARE word boundaries; digits keep capitalizeNext false.
        XCTAssertEqual(refinelApplyTextTransform("foo-bar  baz", "capitalize"), "Foo-Bar  Baz")
        XCTAssertEqual(refinelApplyTextTransform("123abc def", "capitalize"), "123abc Def")
        XCTAssertEqual(refinelApplyTextTransform("café latte", "capitalize"), "Café Latte")

        // Helper inherits fallbackProps when child lacks text-transform.
        XCTAssertEqual(
            RefinelRendererHelpers.applyTextTransform(
                "item",
                props: [:],
                fallbackProps: ["text-transform": .keyword(value: "uppercase")]
            ),
            "ITEM"
        )
        XCTAssertEqual(
            RefinelRendererHelpers.applyTextTransform(
                "Item",
                props: ["text-transform": .keyword(value: "lowercase")],
                fallbackProps: ["text-transform": .keyword(value: "uppercase")]
            ),
            "item"
        )
    }

    // MARK: - 7. ignores-safe-area & renderer smoke check

    func testResolveIgnoresSafeAreaEdges() {
        XCTAssertNil(RefinelRendererHelpers.resolveIgnoresSafeAreaEdges(nil))
        XCTAssertNil(RefinelRendererHelpers.resolveIgnoresSafeAreaEdges(.bool(value: false)))
        XCTAssertNil(RefinelRendererHelpers.resolveIgnoresSafeAreaEdges(.keyword(value: "none")))
        XCTAssertEqual(RefinelRendererHelpers.resolveIgnoresSafeAreaEdges(.bool(value: true)), .all)
        XCTAssertEqual(RefinelRendererHelpers.resolveIgnoresSafeAreaEdges(.keyword(value: "all")), .all)
        XCTAssertEqual(RefinelRendererHelpers.resolveIgnoresSafeAreaEdges(.keyword(value: ":top")), .top)
        XCTAssertEqual(RefinelRendererHelpers.resolveIgnoresSafeAreaEdges(.keyword(value: "bottom")), .bottom)
        XCTAssertEqual(RefinelRendererHelpers.resolveIgnoresSafeAreaEdges(.keyword(value: "horizontal")), .horizontal)
        XCTAssertEqual(RefinelRendererHelpers.resolveIgnoresSafeAreaEdges(.keyword(value: "vertical")), .vertical)
    }

    @MainActor
    func testRendererBuildsAllPhase2BNodes() {
        let client = RefinelDevClient(wsURL: URL(string: "ws://127.0.0.1:4199/ws")!)
        let starShapes = [
            ResolvedIconShape(d: "M 12 2 L 15 9 L 22 9 L 16 14 L 18 21 L 12 17 L 6 21 L 8 14 L 2 9 L 9 9 Z", filled: false),
            ResolvedIconShape(d: "M 12 10 L 13 12 L 11 12 Z", filled: true)
        ]
        let root = RenderNode(
            id: "root",
            kind: "vstack",
            props: [
                ResolvedProp(name: "ignores-safe-area", value: .keyword(value: "top"), provenance: .literal(source: ":top")),
                ResolvedProp(name: "clip", value: .bool(value: true), provenance: .literal(source: "true")),
                ResolvedProp(name: "shadow-spread", value: .number(value: 4), provenance: .literal(source: "4")),
                ResolvedProp(name: "offset-x", value: .number(value: 8), provenance: .literal(source: "8")),
                ResolvedProp(name: "offset-y", value: .number(value: -4), provenance: .literal(source: "-4")),
                ResolvedProp(name: "transition-duration", value: .number(value: 250), provenance: .literal(source: "250")),
                ResolvedProp(name: "transition-easing", value: .keyword(value: "ease-in-out"), provenance: .literal(source: ":ease-in-out"))
            ],
            children: [
                RenderNode(
                    id: "ic1",
                    kind: "icon",
                    props: [
                        ResolvedProp(name: "icon", value: .icon(name: "star", shapes: starShapes), provenance: .literal(source: ":icon/star")),
                        ResolvedProp(name: "size", value: .number(value: 28), provenance: .literal(source: "28")),
                        ResolvedProp(name: "color", value: .color(light: "#2563EB", dark: "#60A5FA"), provenance: .literal(source: "#2563EB")),
                        ResolvedProp(name: "on-tap", value: .action(name: "ping"), provenance: .literal(source: "(call ping)"))
                    ]
                ),
                RenderNode(
                    id: "txt1",
                    kind: "text",
                    props: [
                        ResolvedProp(name: "value", value: .string(value: "hello's world"), provenance: .literal(source: "\"hello's world\"")),
                        ResolvedProp(name: "text-transform", value: .keyword(value: "capitalize"), provenance: .literal(source: ":capitalize")),
                        ResolvedProp(name: "icon", value: .icon(name: "star", shapes: starShapes), provenance: .literal(source: ":icon/star")),
                        ResolvedProp(name: "on-tap", value: .action(name: "ping"), provenance: .literal(source: "(call ping)"))
                    ]
                ),
                RenderNode(
                    id: "branch_if",
                    kind: "if",
                    props: [
                        ResolvedProp(name: "transition", value: .keyword(value: "fade"), provenance: .literal(source: ":fade")),
                        ResolvedProp(name: "duration", value: .number(value: 200), provenance: .literal(source: "200"))
                    ],
                    activeBranch: false,
                    children: [
                        RenderNode(id: "else_txt", kind: "text", props: [ResolvedProp(name: "value", value: .string(value: "Else"), provenance: .literal(source: "\"Else\""))])
                    ]
                ),
                RenderNode(
                    id: "g1",
                    kind: "grid",
                    props: [
                        ResolvedProp(name: "columns", value: .number(value: 2), provenance: .literal(source: "2")),
                        ResolvedProp(name: "clip", value: .bool(value: true), provenance: .literal(source: "true")),
                        ResolvedProp(name: "shadow-spread", value: .number(value: -2), provenance: .literal(source: "-2"))
                    ],
                    children: [
                        RenderNode(id: "gc1", kind: "text", props: [ResolvedProp(name: "value", value: .string(value: "Cell"), provenance: .literal(source: "\"Cell\""))])
                    ]
                ),
                RenderNode(
                    id: "sh1",
                    kind: "sheet",
                    props: [
                        ResolvedProp(name: "bind", value: .stateBind(stateName: "open", value: "true"), provenance: .expression(source: "open")),
                        ResolvedProp(name: "max-height", value: .number(value: 400), provenance: .literal(source: "400")),
                        ResolvedProp(name: "backdrop-blur", value: .number(value: 12), provenance: .literal(source: "12")),
                        ResolvedProp(name: "opacity", value: .number(value: 0.95), provenance: .literal(source: "0.95"))
                    ],
                    children: []
                ),
                RenderNode(
                    id: "dlg1",
                    kind: "dialog",
                    props: [
                        ResolvedProp(name: "bind", value: .stateBind(stateName: "dlg", value: "true"), provenance: .expression(source: "dlg")),
                        ResolvedProp(name: "max-height", value: .number(value: 320), provenance: .literal(source: "320")),
                        ResolvedProp(name: "backdrop-blur", value: .number(value: 8), provenance: .literal(source: "8")),
                        ResolvedProp(name: "shadow-spread", value: .number(value: 6), provenance: .literal(source: "6")),
                        ResolvedProp(name: "opacity", value: .number(value: 0.98), provenance: .literal(source: "0.98"))
                    ],
                    children: []
                )
            ]
        )

        let renderer = RefinelNodeRenderer(node: root, client: client, isRoot: true)
        _ = renderer.body
        _ = RefinelVectorIcon(name: "star", shapes: starShapes, size: 24, color: .blue).body
        _ = RefinelVectorIcon(name: "copy", shapes: [], size: 16, color: .primary).body
    }
}
