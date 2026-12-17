import RefinelDevKit
import Foundation
import SwiftUI
import XCTest

final class RefinelDevKitTests: XCTestCase {
    private let encoder = JSONEncoder()
    private let decoder = JSONDecoder()

    // MARK: - Protocol Codable & Exact Wire Format Tests

    func testRuntimeValueCodableRoundtripAndWireFormat() throws {
        let values: [RuntimeValue] = [
            .int(42),
            .float(1.5),
            .bool(true),
            .string("Count: 42"),
            .unit
        ]
        for value in values {
            let data = try encoder.encode(value)
            let decoded = try decoder.decode(RuntimeValue.self, from: data)
            XCTAssertEqual(decoded, value)
        }

        let strJSON = try jsonObject(for: RuntimeValue.string("hello"))
        XCTAssertEqual(strJSON["type"] as? String, "string")
        XCTAssertEqual(strJSON["value"] as? String, "hello")

        let unitJSON = try jsonObject(for: RuntimeValue.unit)
        XCTAssertEqual(unitJSON["type"] as? String, "unit")
        XCTAssertNil(unitJSON["value"])
    }

    func testCompoundRuntimeValueWireFormatAndRoundtrip() throws {
        let taskRecord = RuntimeValue.record(
            typeName: "Task",
            fields: [
                "id": .int(1),
                "title": .string("Ship pure functions"),
                "priority": .int(2),
                "done": .bool(false)
            ]
        )
        let filterAll = RuntimeValue.enumValue(enumName: "Filter", variant: "All", payload: nil)
        let tooLongErr = RuntimeValue.enumValue(
            enumName: "ValidationError",
            variant: "TooLong",
            payload: .int(100)
        )
        let enumWithOptionNonePayload = RuntimeValue.enumValue(
            enumName: "Wrapper",
            variant: "Boxed",
            payload: .option(nil)
        )
        let optNone = RuntimeValue.option(nil)
        let optSome = RuntimeValue.option(.string("hello"))
        let optNestedNone = RuntimeValue.option(.option(nil))
        let resOk = RuntimeValue.result(ok: true, value: .string("valid"))
        let resErr = RuntimeValue.result(ok: false, value: tooLongErr)
        let emptyList = RuntimeValue.list([])
        let taskList = RuntimeValue.list([taskRecord, filterAll, optNone, resErr])

        let values: [RuntimeValue] = [
            emptyList,
            taskList,
            taskRecord,
            filterAll,
            tooLongErr,
            enumWithOptionNonePayload,
            optNone,
            optSome,
            optNestedNone,
            resOk,
            resErr
        ]

        // 1. Codable roundtrip & Hashable/Set compatibility
        var seen = Set<RuntimeValue>()
        for value in values {
            let data = try encoder.encode(value)
            let decoded = try decoder.decode(RuntimeValue.self, from: data)
            XCTAssertEqual(decoded, value)
            seen.insert(decoded)
        }
        XCTAssertEqual(seen.count, values.count)

        // 2. Exact Rust serde JSON wire format checks
        let emptyListJSON = try jsonObject(for: emptyList)
        XCTAssertEqual(emptyListJSON["type"] as? String, "list")
        let emptyArr = try XCTUnwrap(emptyListJSON["value"] as? [Any])
        XCTAssertTrue(emptyArr.isEmpty)

        let recordJSON = try jsonObject(for: taskRecord)
        XCTAssertEqual(recordJSON["type"] as? String, "record")
        let recordVal = try XCTUnwrap(recordJSON["value"] as? [String: Any])
        XCTAssertEqual(recordVal["type_name"] as? String, "Task")
        let fields = try XCTUnwrap(recordVal["fields"] as? [String: Any])
        let idField = try XCTUnwrap(fields["id"] as? [String: Any])
        XCTAssertEqual(idField["type"] as? String, "int")
        XCTAssertEqual(idField["value"] as? Int, 1)
        let titleField = try XCTUnwrap(fields["title"] as? [String: Any])
        XCTAssertEqual(titleField["type"] as? String, "string")
        XCTAssertEqual(titleField["value"] as? String, "Ship pure functions")

        // Enum without payload MUST omit "payload" key (matching Rust skip_serializing_if)
        let enumUnitJSON = try jsonObject(for: filterAll)
        XCTAssertEqual(enumUnitJSON["type"] as? String, "enum")
        let enumUnitVal = try XCTUnwrap(enumUnitJSON["value"] as? [String: Any])
        XCTAssertEqual(enumUnitVal["enum_name"] as? String, "Filter")
        XCTAssertEqual(enumUnitVal["variant"] as? String, "All")
        XCTAssertFalse(enumUnitVal.keys.contains("payload"))

        // Enum with payload encodes "payload"
        let enumPayloadJSON = try jsonObject(for: tooLongErr)
        XCTAssertEqual(enumPayloadJSON["type"] as? String, "enum")
        let enumPayloadVal = try XCTUnwrap(enumPayloadJSON["value"] as? [String: Any])
        XCTAssertEqual(enumPayloadVal["enum_name"] as? String, "ValidationError")
        XCTAssertEqual(enumPayloadVal["variant"] as? String, "TooLong")
        let innerPayload = try XCTUnwrap(enumPayloadVal["payload"] as? [String: Any])
        XCTAssertEqual(innerPayload["type"] as? String, "int")
        XCTAssertEqual(innerPayload["value"] as? Int, 100)

        // Enum whose payload is Option(None) keeps "payload" key containing {"type":"option","value":null}
        let enumOptNoneJSON = try jsonObject(for: enumWithOptionNonePayload)
        let enumOptNoneVal = try XCTUnwrap(enumOptNoneJSON["value"] as? [String: Any])
        let enumOptInner = try XCTUnwrap(enumOptNoneVal["payload"] as? [String: Any])
        XCTAssertEqual(enumOptInner["type"] as? String, "option")
        XCTAssertTrue(enumOptInner["value"] is NSNull)

        // Option(nil) MUST explicitly encode "value": null
        let optNoneJSON = try jsonObject(for: optNone)
        XCTAssertEqual(optNoneJSON["type"] as? String, "option")
        XCTAssertTrue(optNoneJSON.keys.contains("value"))
        XCTAssertTrue(optNoneJSON["value"] is NSNull)

        // Option(Some) encodes nested RuntimeValue under "value"
        let optSomeJSON = try jsonObject(for: optSome)
        XCTAssertEqual(optSomeJSON["type"] as? String, "option")
        let optSomeVal = try XCTUnwrap(optSomeJSON["value"] as? [String: Any])
        XCTAssertEqual(optSomeVal["type"] as? String, "string")
        XCTAssertEqual(optSomeVal["value"] as? String, "hello")

        // Nested Option(Some(Option(None))) preserves outer Some vs inner None
        let optNestedJSON = try jsonObject(for: optNestedNone)
        XCTAssertEqual(optNestedJSON["type"] as? String, "option")
        let optNestedInner = try XCTUnwrap(optNestedJSON["value"] as? [String: Any])
        XCTAssertEqual(optNestedInner["type"] as? String, "option")
        XCTAssertTrue(optNestedInner["value"] is NSNull)

        // Result ok / err
        let resOkJSON = try jsonObject(for: resOk)
        XCTAssertEqual(resOkJSON["type"] as? String, "result")
        let resOkVal = try XCTUnwrap(resOkJSON["value"] as? [String: Any])
        XCTAssertEqual(resOkVal["ok"] as? Bool, true)
        let resOkInner = try XCTUnwrap(resOkVal["value"] as? [String: Any])
        XCTAssertEqual(resOkInner["type"] as? String, "string")
        XCTAssertEqual(resOkInner["value"] as? String, "valid")

        let resErrJSON = try jsonObject(for: resErr)
        XCTAssertEqual(resErrJSON["type"] as? String, "result")
        let resErrVal = try XCTUnwrap(resErrJSON["value"] as? [String: Any])
        XCTAssertEqual(resErrVal["ok"] as? Bool, false)
        let resErrInner = try XCTUnwrap(resErrVal["value"] as? [String: Any])
        XCTAssertEqual(resErrInner["type"] as? String, "enum")

        // 3. Verbatim Rust serde JSON decoding (including optional null payload on enum)
        let rustFixtures: [(String, RuntimeValue)] = [
            (
                #"{"type":"list","value":[{"type":"int","value":1},{"type":"string","value":"a"}]}"#,
                .list([.int(1), .string("a")])
            ),
            (
                #"{"type":"record","value":{"type_name":"Task","fields":{"done":{"type":"bool","value":false},"id":{"type":"int","value":1},"priority":{"type":"int","value":2},"title":{"type":"string","value":"Ship pure functions"}}}}"#,
                taskRecord
            ),
            (
                #"{"type":"enum","value":{"enum_name":"Filter","variant":"All"}}"#,
                filterAll
            ),
            (
                #"{"type":"enum","value":{"enum_name":"Filter","variant":"All","payload":null}}"#,
                filterAll
            ),
            (
                #"{"type":"enum","value":{"enum_name":"ValidationError","variant":"TooLong","payload":{"type":"int","value":100}}}"#,
                tooLongErr
            ),
            (
                #"{"type":"option","value":null}"#,
                optNone
            ),
            (
                #"{"type":"option","value":{"type":"string","value":"hello"}}"#,
                optSome
            ),
            (
                #"{"type":"result","value":{"ok":true,"value":{"type":"string","value":"valid"}}}"#,
                resOk
            ),
            (
                #"{"type":"result","value":{"ok":false,"value":{"type":"enum","value":{"enum_name":"ValidationError","variant":"TooLong","payload":{"type":"int","value":100}}}}}"#,
                resErr
            )
        ]
        for (rawJSON, expected) in rustFixtures {
            let decoded = try decoder.decode(RuntimeValue.self, from: Data(rawJSON.utf8))
            XCTAssertEqual(decoded, expected)
        }

        // 4. Compound values embedded inside ClientMessage / RenderDiff roundtrip cleanly
        let setStateMsg = ClientMessage.setState(name: "tasks", value: taskList)
        XCTAssertEqual(
            try decoder.decode(ClientMessage.self, from: try encoder.encode(setStateMsg)),
            setStateMsg
        )
        let diff = RenderDiff(
            revision: 4,
            stateChanges: [
                "tasks": taskList,
                "filter": filterAll,
                "selected": optNone,
                "last_result": resErr
            ]
        )
        XCTAssertEqual(
            try decoder.decode(RenderDiff.self, from: try encoder.encode(diff)),
            diff
        )

        // 5. displayString and stringValue helpers
        XCTAssertEqual(RuntimeValue.list([.int(1), .string("a")]).displayString, #"[1, "a"]"#)
        XCTAssertEqual(filterAll.displayString, "Filter/All")
        XCTAssertEqual(tooLongErr.displayString, "ValidationError/TooLong(100)")
        XCTAssertEqual(optNone.displayString, "none")
        XCTAssertEqual(optSome.displayString, #"some("hello")"#)
        XCTAssertEqual(resOk.displayString, #"ok("valid")"#)
        XCTAssertEqual(resErr.displayString, "err(ValidationError/TooLong(100))")
        XCTAssertEqual(
            RuntimeValue.record(typeName: "Point", fields: ["y": .int(2), "x": .int(1)]).displayString,
            "Point(x: 1, y: 2)"
        )
        XCTAssertNil(taskList.stringValue)
        XCTAssertNil(taskRecord.stringValue)
        XCTAssertNil(filterAll.stringValue)
        XCTAssertNil(optNone.stringValue)
        XCTAssertNil(resOk.stringValue)
    }

    func testServerMessagesCodableRoundtrip() throws {
        let snapshot = makeSampleSnapshot(count: 1)
        let diff = RenderDiff(
            revision: 2,
            stateChanges: ["count": .int(2)],
            tokensChanged: true,
            tokens: snapshot.tokens,
            nodePatches: [
                NodePatch(
                    id: "title",
                    props: [
                        ResolvedProp(
                            name: "size",
                            value: .number(value: 34),
                            provenance: .literal(source: "34")
                        )
                    ],
                    activeBranch: nil
                )
            ],
            fullTree: nil,
            animations: ["card", "row_btn"]
        )

        let messages: [ServerMessage] = [
            .snapshot(snapshot: snapshot, source: "(app CounterApp ...)", canUndo: true, canRedo: false),
            .diff(diff: diff, canUndo: true, canRedo: true),
            .variants(
                active: true,
                variants: [
                    VariantSnapshot(
                        id: "v1",
                        title: "Compact",
                        snapshot: snapshot,
                        sharedStateKeys: ["count", "input-text"],
                        localStateKeys: ["accent"]
                    )
                ],
                canUndo: true,
                canRedo: false
            ),
            .capabilityRequest(requestId: "req-1", capability: "clipboard/copy", args: [.string("1")]),
            .editAck(ok: true, revision: 3, error: nil),
            .editAck(ok: false, revision: 3, error: "verification failed"),
            .error(message: "invalid frame")
        ]

        for message in messages {
            let data = try encoder.encode(message)
            let decoded = try decoder.decode(ServerMessage.self, from: data)
            XCTAssertEqual(decoded, message)
        }

        let capJSON = try jsonObject(
            for: ServerMessage.capabilityRequest(requestId: "r1", capability: "clipboard/copy", args: [.string("0")])
        )
        XCTAssertEqual(capJSON["type"] as? String, "capability_request")
        XCTAssertEqual(capJSON["request_id"] as? String, "r1")
    }

    @MainActor
    func testDiffAnimationsDecodeAndAdvanceReplayTokens() async throws {
        let decoder = JSONDecoder()
        let legacy = try decoder.decode(
            RenderDiff.self,
            from: Data(
                #"{"revision":1,"state_changes":{},"tokens_changed":false,"tokens":null,"node_patches":[],"full_tree":null}"#.utf8
            )
        )
        XCTAssertEqual(legacy.animations, [])

        let client = RefinelDevClient()
        let snap = makeSampleSnapshot(count: 1)
        await client.handleServerMessage(.snapshot(snapshot: snap, source: "(app ...)"))
        await client.handleServerMessage(
            .diff(diff: RenderDiff(revision: 2, animations: ["card", "card", "row_btn"]))
        )
        XCTAssertEqual(client.animationReplayTokens["card"], 2)
        XCTAssertEqual(client.animationReplayTokens["row_btn"], 1)
        XCTAssertEqual(
            client.animationReplayToken(for: RenderNode(id: "card", kind: "box")),
            2
        )
        XCTAssertEqual(
            client.animationReplayToken(
                for: RenderNode(id: "row_btn#1", kind: "button", sourceId: "row_btn")
            ),
            1
        )

        await client.handleServerMessage(.snapshot(snapshot: snap, source: "(app ...)"))
        XCTAssertTrue(client.animationReplayTokens.isEmpty)
    }

    func testClientMessagesUseTypeTagAndRewriteOpsUseOpTag() throws {
        let ops: [RewriteOp] = [
            .setNodePropLiteral(nodeId: "title", prop: "size", value: .int(34)),
            .setNodePropLiteral(nodeId: "title", prop: "weight", value: .keyword("semibold")),
            .setNodePropLiteral(nodeId: "title", prop: "color", value: .str("#EF4444")),
            .setNodePropToken(nodeId: "copy_btn", prop: "bg", tokenRef: ":color/primary"),
            .removeNodeProp(nodeId: "title", prop: "font"),
            .updateColorToken(name: "primary", light: "#EF4444", dark: nil),
            .updateNumberToken(category: .space, name: "md", value: 20.0),
            .updateNumberToken(category: .radius, name: "md", value: 16.0),
            .replaceScreen(screenName: "Home", newSexpr: "(screen Home ...)")
        ]

        let messages: [ClientMessage] = [
            .invokeAction(action: "increment", args: []),
            .invokeEvent(event: "tap", sourceId: "press_btn"),
            .selectNode(nodeId: "title", property: "value", aiRequest: "change label format"),
            .commitEdit(ops: ops),
            .capabilityResult(requestId: "req-9", ok: true, value: .unit, error: nil),
            .setMockMode(enabled: true)
        ]

        for message in messages {
            let data = try encoder.encode(message)
            let decoded = try decoder.decode(ClientMessage.self, from: data)
            XCTAssertEqual(decoded, message)
        }

        // Explicitly verify wire discriminator for EVERY ClientMessage variant is "type"
        let invokeJSON = try jsonObject(for: ClientMessage.invokeAction(action: "increment", args: []))
        XCTAssertEqual(invokeJSON["type"] as? String, "invoke_action")

        let invokeEventJSON = try jsonObject(for: ClientMessage.invokeEvent(event: "tap", sourceId: "press_btn"))
        XCTAssertEqual(invokeEventJSON["type"] as? String, "invoke_event")
        XCTAssertEqual(invokeEventJSON["event"] as? String, "tap")
        XCTAssertEqual(invokeEventJSON["source_id"] as? String, "press_btn")

        let selectJSON = try jsonObject(for: ClientMessage.selectNode(nodeId: "title", property: "value", aiRequest: "fix"))
        XCTAssertEqual(selectJSON["type"] as? String, "select_node")
        XCTAssertEqual(selectJSON["node_id"] as? String, "title")
        XCTAssertEqual(selectJSON["ai_request"] as? String, "fix")

        let commitJSON = try jsonObject(for: ClientMessage.commitEdit(ops: [ops[0], ops[5]]))
        XCTAssertEqual(commitJSON["type"] as? String, "commit_edit")
        let encodedOps = try XCTUnwrap(commitJSON["ops"] as? [[String: Any]])
        XCTAssertEqual(encodedOps[0]["op"] as? String, "set_node_prop_literal")
        let literalObj = try XCTUnwrap(encodedOps[0]["value"] as? [String: Any])
        XCTAssertEqual(literalObj["type"] as? String, "int")
        XCTAssertEqual(encodedOps[1]["op"] as? String, "update_color_token")
        XCTAssertEqual(encodedOps[1]["light"] as? String, "#EF4444")
        XCTAssertTrue(encodedOps[1]["dark"] is NSNull)

        let literalStrJSON = try jsonObject(for: LiteralValue.str("#2563EB"))
        XCTAssertEqual(literalStrJSON["type"] as? String, "str")

        let capResultJSON = try jsonObject(
            for: ClientMessage.capabilityResult(requestId: "req-9", ok: true, value: .unit, error: nil)
        )
        XCTAssertEqual(capResultJSON["type"] as? String, "capability_result")
        XCTAssertNil(capResultJSON["op"])
        XCTAssertEqual(capResultJSON["request_id"] as? String, "req-9")

        let mockModeJSON = try jsonObject(for: ClientMessage.setMockMode(enabled: true))
        XCTAssertEqual(mockModeJSON["type"] as? String, "set_mock_mode")
        XCTAssertNil(mockModeJSON["op"])
        XCTAssertEqual(mockModeJSON["enabled"] as? Bool, true)
    }

    func testPercentPropValueAndLiteralWireFormat() throws {
        let encodedPercent = try jsonObject(for: ResolvedPropValue.percent(value: 50.5))
        XCTAssertEqual(encodedPercent["type"] as? String, "percent")
        XCTAssertEqual(encodedPercent["value"] as? Double, 50.5)
        let decodedPercent = try decoder.decode(
            ResolvedPropValue.self,
            from: try encoder.encode(ResolvedPropValue.percent(value: 50.5))
        )
        XCTAssertEqual(decodedPercent, .percent(value: 50.5))

        let rawNodeJSON = """
        {
            "id": "half",
            "kind": "box",
            "props": [
                {
                    "name": "width",
                    "value": { "type": "percent", "value": 50 },
                    "provenance": { "kind": "literal", "source": "50%" }
                }
            ],
            "children": []
        }
        """
        let node = try decoder.decode(RenderNode.self, from: Data(rawNodeJSON.utf8))
        XCTAssertEqual(node.prop(named: "width")?.value, .percent(value: 50))

        let encodedLiteral = try jsonObject(for: LiteralValue.percent(33.5))
        XCTAssertEqual(encodedLiteral["type"] as? String, "percent")
        XCTAssertEqual(encodedLiteral["value"] as? Double, 33.5)
        let decodedLiteral = try decoder.decode(
            LiteralValue.self,
            from: try encoder.encode(LiteralValue.percent(33.5))
        )
        XCTAssertEqual(decodedLiteral, .percent(33.5))
    }

    func testTextFieldStateBindDecodingAndRoundtrip() throws {
        let rawJSON = """
        {
            "id": "memo_input",
            "kind": "text-field",
            "props": [
                {
                    "name": "placeholder",
                    "value": { "type": "string", "value": "Type here" },
                    "provenance": { "kind": "literal", "source": "\\"Type here\\"" }
                },
                {
                    "name": "bind",
                    "value": { "type": "state_bind", "state_name": "input-text", "value": "hello" },
                    "provenance": { "kind": "expression", "source": "input-text" }
                },
                {
                    "name": "font",
                    "value": { "type": "keyword", "value": "rounded" },
                    "provenance": { "kind": "literal", "source": ":rounded" }
                }
            ],
            "children": []
        }
        """

        let node = try decoder.decode(RenderNode.self, from: Data(rawJSON.utf8))
        XCTAssertEqual(node.id, "memo_input")
        XCTAssertEqual(node.kind, "text-field")
        XCTAssertEqual(node.prop(named: "bind")?.value, .stateBind(stateName: "input-text", value: "hello"))
        XCTAssertEqual(node.prop(named: "bind")?.provenance, .expression(source: "input-text"))

        let encodedBind = try jsonObject(for: ResolvedPropValue.stateBind(stateName: "input-text", value: "abc"))
        XCTAssertEqual(encodedBind["type"] as? String, "state_bind")
        XCTAssertEqual(encodedBind["state_name"] as? String, "input-text")
        XCTAssertEqual(encodedBind["value"] as? String, "abc")

        let redecoded = try decoder.decode(
            ResolvedPropValue.self,
            from: try encoder.encode(ResolvedPropValue.stateBind(stateName: "input-text", value: "abc"))
        )
        XCTAssertEqual(redecoded, .stateBind(stateName: "input-text", value: "abc"))
    }

    func testServerMessageVariantsAndOptionalUndoRedoDecoding() throws {
        let sample = makeSampleSnapshot(count: 3)
        let snapshotData = try encoder.encode(sample)
        let snapshotString = try XCTUnwrap(String(data: snapshotData, encoding: .utf8))

        // Snapshot without can_undo / can_redo defaults both to false
        let legacySnapshotJSON = """
        {
            "type": "snapshot",
            "snapshot": \(snapshotString),
            "source": "(app CounterApp ...)"
        }
        """
        let decodedLegacy = try decoder.decode(ServerMessage.self, from: Data(legacySnapshotJSON.utf8))
        XCTAssertEqual(
            decodedLegacy,
            .snapshot(snapshot: sample, source: "(app CounterApp ...)", canUndo: false, canRedo: false)
        )

        // Variants message decoding with exact Rust wire keys
        let variantsJSON = """
        {
            "type": "variants",
            "active": true,
            "variants": [
                {
                    "id": "v1",
                    "title": "案A",
                    "snapshot": \(snapshotString),
                    "shared_state_keys": ["count", "input-text"],
                    "local_state_keys": ["draft"]
                }
            ],
            "can_undo": true,
            "can_redo": false
        }
        """
        let decodedVariants = try decoder.decode(ServerMessage.self, from: Data(variantsJSON.utf8))
        guard case .variants(let active, let variants, let canUndo, let canRedo) = decodedVariants else {
            return XCTFail("Expected .variants server message")
        }
        XCTAssertTrue(active)
        XCTAssertTrue(canUndo)
        XCTAssertFalse(canRedo)
        XCTAssertEqual(variants.count, 1)
        XCTAssertEqual(variants[0].id, "v1")
        XCTAssertEqual(variants[0].title, "案A")
        XCTAssertEqual(variants[0].sharedStateKeys, ["count", "input-text"])
        XCTAssertEqual(variants[0].localStateKeys, ["draft"])
    }

    func testClientMessageV2EncodingWireFormat() throws {
        let v2Messages: [ClientMessage] = [
            .setState(name: "input-text", value: .string("hello")),
            .undo,
            .redo,
            .invokeVariantAction(variantId: "v1", action: "increment", args: [.int(1)]),
            .setVariantState(variantId: "v1", name: "input-text", value: .string("draft")),
            .adoptVariant(variantId: "v2"),
            .dismissVariants
        ]

        for message in v2Messages {
            let data = try encoder.encode(message)
            let decoded = try decoder.decode(ClientMessage.self, from: data)
            XCTAssertEqual(decoded, message)
        }

        let setStateJSON = try jsonObject(for: ClientMessage.setState(name: "input-text", value: .string("hello")))
        XCTAssertEqual(setStateJSON["type"] as? String, "set_state")
        XCTAssertEqual(setStateJSON["name"] as? String, "input-text")
        let setStateVal = try XCTUnwrap(setStateJSON["value"] as? [String: Any])
        XCTAssertEqual(setStateVal["type"] as? String, "string")
        XCTAssertEqual(setStateVal["value"] as? String, "hello")

        let undoJSON = try jsonObject(for: ClientMessage.undo)
        XCTAssertEqual(undoJSON["type"] as? String, "undo")

        let redoJSON = try jsonObject(for: ClientMessage.redo)
        XCTAssertEqual(redoJSON["type"] as? String, "redo")

        let invokeVarJSON = try jsonObject(
            for: ClientMessage.invokeVariantAction(variantId: "v1", action: "increment", args: [])
        )
        XCTAssertEqual(invokeVarJSON["type"] as? String, "invoke_variant_action")
        XCTAssertEqual(invokeVarJSON["variant_id"] as? String, "v1")
        XCTAssertEqual(invokeVarJSON["action"] as? String, "increment")

        let setVarStateJSON = try jsonObject(
            for: ClientMessage.setVariantState(variantId: "v1", name: "input-text", value: .string("hi"))
        )
        XCTAssertEqual(setVarStateJSON["type"] as? String, "set_variant_state")
        XCTAssertEqual(setVarStateJSON["variant_id"] as? String, "v1")
        XCTAssertEqual(setVarStateJSON["name"] as? String, "input-text")

        let adoptJSON = try jsonObject(for: ClientMessage.adoptVariant(variantId: "v2"))
        XCTAssertEqual(adoptJSON["type"] as? String, "adopt_variant")
        XCTAssertEqual(adoptJSON["variant_id"] as? String, "v2")

        let dismissJSON = try jsonObject(for: ClientMessage.dismissVariants)
        XCTAssertEqual(dismissJSON["type"] as? String, "dismiss_variants")
    }

    @MainActor
    func testCustomFontOverrideResolutionAndTypographyDescriptors() async {
        XCTAssertEqual(
            RefinelTypography.descriptor(fontProp: .keyword(value: "system"), size: 16, weightKeyword: "medium"),
            .system(design: "system", size: 16, weight: "medium")
        )
        XCTAssertEqual(
            RefinelTypography.descriptor(fontProp: .keyword(value: "default"), size: 16, weightKeyword: "regular"),
            .system(design: "system", size: 16, weight: "regular")
        )
        XCTAssertEqual(
            RefinelTypography.descriptor(fontProp: .keyword(value: "rounded"), size: 18, weightKeyword: "semibold"),
            .system(design: "rounded", size: 18, weight: "semibold")
        )
        XCTAssertEqual(
            RefinelTypography.descriptor(fontProp: .keyword(value: "serif"), size: 16, weightKeyword: "regular"),
            .system(design: "serif", size: 16, weight: "regular")
        )
        XCTAssertEqual(
            RefinelTypography.descriptor(fontProp: .keyword(value: "monospaced"), size: 14, weightKeyword: "bold"),
            .system(design: "mono", size: 14, weight: "bold")
        )
        XCTAssertEqual(
            RefinelTypography.descriptor(fontProp: .string(value: "Georgia"), size: 20, weightKeyword: "bold"),
            .custom(name: "Georgia", size: 20, weight: "bold")
        )

        let client = RefinelDevClient()
        let memoField = RenderNode(
            id: "memo_input",
            kind: "text-field",
            props: [
                ResolvedProp(
                    name: "bind",
                    value: .stateBind(stateName: "input-text", value: "hello"),
                    provenance: .expression(source: "input-text")
                ),
                ResolvedProp(
                    name: "font",
                    value: .keyword(value: "rounded"),
                    provenance: .literal(source: ":rounded")
                ),
                ResolvedProp(
                    name: "size",
                    value: .number(value: 16),
                    provenance: .literal(source: "16")
                ),
                ResolvedProp(
                    name: "weight",
                    value: .keyword(value: "medium"),
                    provenance: .literal(source: ":medium")
                )
            ]
        )

        client.setLiveNodePropOverride(nodeID: "memo_input", prop: "font", value: .string(value: "Avenir Next"))
        client.setLiveNodePropOverride(nodeID: "memo_input", prop: "size", value: .number(value: 22))
        client.setLiveNodePropOverride(nodeID: "memo_input", prop: "weight", value: .keyword(value: "bold"))

        let effective = client.effectiveProps(for: memoField)
        let resolvedFont = RefinelTypography.descriptor(
            fontProp: effective["font"],
            size: { if case .number(let n) = effective["size"] { return CGFloat(n) } else { return 16 } }(),
            weightKeyword: { if case .keyword(let w) = effective["weight"] { return w } else { return nil } }()
        )
        XCTAssertEqual(resolvedFont, .custom(name: "Avenir Next", size: 22, weight: "bold"))
    }

    func testTextWrapResolution() {
        XCTAssertEqual(RefinelTextWrap.resolve(.keyword(value: "wrap")), .wrap)
        XCTAssertEqual(RefinelTextWrap.resolve(.keyword(value: ":nowrap")), .nowrap)
        XCTAssertEqual(RefinelTextWrap.resolve(.keyword(value: "ELLIPSIS")), .ellipsis)
        XCTAssertEqual(RefinelTextWrap.resolve(.string(value: "nowrap")), .nowrap)
        XCTAssertEqual(RefinelTextWrap.resolve(.bool(value: false)), .nowrap)
        XCTAssertEqual(RefinelTextWrap.resolve(.bool(value: true)), .wrap)
        XCTAssertEqual(RefinelTextWrap.resolve(.number(value: 1)), .wrap)
        XCTAssertEqual(RefinelTextWrap.resolve(nil), .wrap)
    }

    @MainActor
    func testClientUndoRedoAndComparisonModeActions() async {
        let client = RefinelDevClient()
        var sent: [ClientMessage] = []
        client.outgoingMessageHandler = { message in
            sent.append(message)
        }

        let snap = makeSampleSnapshot(count: 2)
        await client.handleServerMessage(.snapshot(snapshot: snap, source: "(app ...)", canUndo: true, canRedo: false))
        XCTAssertTrue(client.canUndo)
        XCTAssertFalse(client.canRedo)

        // Redo is gated when canRedo == false
        client.redo()
        await Task.yield()
        XCTAssertTrue(sent.isEmpty)

        // Undo sends .undo
        client.undo()
        await Task.yield()
        XCTAssertEqual(sent.last, .undo)

        // Diff updates canUndo / canRedo
        await client.handleServerMessage(.diff(diff: RenderDiff(revision: 2), canUndo: false, canRedo: true))
        XCTAssertFalse(client.canUndo)
        XCTAssertTrue(client.canRedo)

        client.redo()
        await Task.yield()
        XCTAssertEqual(sent.last, .redo)

        // Variants activate comparison mode
        let v1 = VariantSnapshot(id: "v1", title: "案A", snapshot: snap, sharedStateKeys: ["count"], localStateKeys: [])
        let v2 = VariantSnapshot(id: "v2", title: "案B", snapshot: snap, sharedStateKeys: ["count"], localStateKeys: ["extra"])
        await client.handleServerMessage(.variants(active: true, variants: [v1, v2], canUndo: true, canRedo: false))
        XCTAssertTrue(client.variantsActive)
        XCTAssertEqual(client.variants.count, 2)

        client.invokeVariantAction(variantId: "v1", action: "increment")
        client.setVariantState(variantId: "v1", name: "input-text", value: .string("sync"))
        client.adoptVariant(variantId: "v2")
        client.dismissVariants()
        await Task.yield()

        XCTAssertTrue(sent.contains(.invokeVariantAction(variantId: "v1", action: "increment", args: [])))
        XCTAssertTrue(sent.contains(.setVariantState(variantId: "v1", name: "input-text", value: .string("sync"))))
        XCTAssertTrue(sent.contains(.adoptVariant(variantId: "v2")))
        XCTAssertTrue(sent.contains(.dismissVariants))

        await client.handleServerMessage(.variants(active: false, variants: [], canUndo: true, canRedo: false))
        XCTAssertFalse(client.variantsActive)
        XCTAssertTrue(client.variants.isEmpty)
    }

    @MainActor
    func testClientInvokeEventAndDeclarativeTriggerLookup() async {
        let client = RefinelDevClient()
        var sent: [ClientMessage] = []
        client.outgoingMessageHandler = { message in
            sent.append(message)
        }

        let base = makeSampleSnapshot(count: 1)
        let triggerTree = RenderNode(
            id: "home",
            kind: "vstack",
            children: [
                RenderNode(
                    id: "card",
                    kind: "box",
                    props: [
                        ResolvedProp(
                            name: "animate-on",
                            value: .keyword(value: "tap/press_btn"),
                            provenance: .literal(source: ":tap/press_btn")
                        )
                    ]
                )
            ]
        )
        let snapshot = RuntimeSnapshot(
            appName: base.appName,
            screen: base.screen,
            tokens: base.tokens,
            capabilities: base.capabilities,
            state: base.state,
            tree: triggerTree,
            revision: 1
        )
        await client.handleServerMessage(.snapshot(snapshot: snapshot, source: "(app ...)"))

        XCTAssertTrue(client.hasAnimationTrigger(event: "tap", sourceId: "press_btn"))
        XCTAssertFalse(client.hasAnimationTrigger(event: "submit", sourceId: "press_btn"))

        client.invokeEvent("tap", sourceId: "press_btn")
        await Task.yield()
        XCTAssertEqual(sent.last, .invokeEvent(event: "tap", sourceId: "press_btn"))
    }

    // MARK: - Hex Color Parsing & Formatting Tests

    func testHexColorParsingAndColorToHexRoundtrip() throws {
        let primary = try XCTUnwrap(RefinelRGBA(hex: "#2563EB"))
        XCTAssertEqual(primary.hexString, "#2563EB")

        let lowerNoHash = try XCTUnwrap(RefinelRGBA(hex: "0f172a"))
        XCTAssertEqual(lowerNoHash.hexString, "#0F172A")

        let withAlpha = try XCTUnwrap(RefinelRGBA(hex: "#EF444480"))
        XCTAssertEqual(withAlpha.hexString, "#EF444480")
        XCTAssertEqual(withAlpha.alpha, 128.0 / 255.0, accuracy: 0.001)

        XCTAssertNil(RefinelRGBA(hex: "#12345"))
        XCTAssertNil(RefinelRGBA(hex: "not-a-color"))

        let swiftColor = try XCTUnwrap(Color(refinelHex: "#2563EB"))
        XCTAssertEqual(swiftColor.toHexString(), "#2563EB")

        let alphaColor = try XCTUnwrap(Color(refinelHex: "#EF444480"))
        XCTAssertEqual(alphaColor.toHexString(), "#EF444480")
    }

    // MARK: - 60fps Local Override Merging Without State Reset

    @MainActor
    func testLiveOverridesMergeAt60FpsWithoutResettingState() async {
        let client = RefinelDevClient()
        var sentMessages: [ClientMessage] = []
        client.outgoingMessageHandler = { message in
            sentMessages.append(message)
        }

        let snapshot = makeSampleSnapshot(count: 5)
        await client.handleServerMessage(.snapshot(snapshot: snapshot, source: "(app CounterApp ...)"))
        XCTAssertEqual(client.snapshot?.state["count"], .int(5))

        // 1. Live node literal override does NOT reset state or send WebSocket traffic
        client.setLiveNodePropOverride(nodeID: "title", prop: "size", value: .number(value: 44))
        let titleNode = client.snapshot?.tree.findNode(id: "title")
        XCTAssertNotNil(titleNode)
        if let titleNode {
            let effective = client.effectiveProps(for: titleNode)
            XCTAssertEqual(effective["size"], .number(value: 44))
        }
        XCTAssertEqual(client.snapshot?.state["count"], .int(5))
        XCTAssertTrue(sentMessages.isEmpty)

        // 2. Live color token override propagates simultaneously to EVERY node referencing :color/primary
        client.setLiveColorTokenOverride(name: "primary", light: "#DC2626", dark: "#F87171")
        if let copyBtn = client.snapshot?.tree.findNode(id: "copy_btn"),
           let accentBadge = client.snapshot?.tree.findNode(id: "accent_dot") {
            XCTAssertEqual(
                client.effectiveProps(for: copyBtn)["bg"],
                .color(light: "#DC2626", dark: "#F87171")
            )
            XCTAssertEqual(
                client.effectiveProps(for: accentBadge)["bg"],
                .color(light: "#DC2626", dark: "#F87171")
            )
        } else {
            XCTFail("Expected copy_btn and accent_dot in sample tree")
        }

        // 3. Live number token override propagates to EVERY node referencing :space/md
        client.setLiveNumberTokenOverride(category: .space, name: "md", value: 28)
        if let home = client.snapshot?.tree.findNode(id: "home") {
            XCTAssertEqual(client.effectiveProps(for: home)["gap"], .number(value: 28))
        }

        // State must remain completely untouched
        XCTAssertEqual(client.snapshot?.state["count"], .int(5))
        XCTAssertEqual(client.snapshot?.state["copied"], .bool(false))
        XCTAssertTrue(sentMessages.isEmpty)

        // 4. Applying server diff clears preview overrides while preserving live count == 5
        let diff = RenderDiff(
            revision: 2,
            stateChanges: [:],
            tokensChanged: false,
            tokens: nil,
            nodePatches: [
                NodePatch(
                    id: "title",
                    props: [
                        ResolvedProp(
                            name: "value",
                            value: .string(value: "Count: 5"),
                            provenance: .expression(source: "(str \"Count: \" count)")
                        ),
                        ResolvedProp(
                            name: "size",
                            value: .number(value: 44),
                            provenance: .literal(source: "44")
                        )
                    ],
                    activeBranch: nil
                )
            ],
            fullTree: nil
        )
        await client.handleServerMessage(.diff(diff: diff))
        XCTAssertTrue(client.liveNodeOverrides.isEmpty)
        XCTAssertTrue(client.liveColorTokenOverrides.isEmpty)
        XCTAssertTrue(client.liveNumberTokenOverrides.isEmpty)
        XCTAssertEqual(client.snapshot?.revision, 2)
        XCTAssertEqual(client.snapshot?.state["count"], .int(5))
        if let updatedTitle = client.snapshot?.tree.findNode(id: "title") {
            XCTAssertEqual(client.effectiveProps(for: updatedTitle)["size"], .number(value: 44))
        }
    }

    // MARK: - MockClipboardCapability Execution Tests

    @MainActor
    func testMockClipboardCapabilityAndClientRoundtrip() async throws {
        let mockClipboard = MockClipboardCapability()
        XCTAssertTrue(mockClipboard.supports(capability: "clipboard/copy"))
        XCTAssertFalse(mockClipboard.supports(capability: "camera/capture"))

        let directResult = try await mockClipboard.execute(capability: "clipboard/copy", args: [.string("direct-test")])
        XCTAssertEqual(directResult, .unit)
        XCTAssertEqual(mockClipboard.lastCopiedText, "direct-test")
        mockClipboard.reset()

        let client = RefinelDevClient(mockClipboard: mockClipboard)
        var sentMessages: [ClientMessage] = []
        client.outgoingMessageHandler = { message in
            sentMessages.append(message)
        }

        // Enable mock mode and let async handler flush
        client.mockCapabilitiesEnabled = true
        await Task.yield()
        XCTAssertEqual(sentMessages.last, .setMockMode(enabled: true))

        // Server requests clipboard/copy
        await client.handleServerMessage(
            .capabilityRequest(requestId: "cap-42", capability: "clipboard/copy", args: [.string("7")])
        )
        await Task.yield()

        XCTAssertEqual(mockClipboard.copiedTexts, ["7"])
        XCTAssertEqual(
            sentMessages.last,
            .capabilityResult(requestId: "cap-42", ok: true, value: .unit, error: nil)
        )

        // Unsupported capability reports error cleanly
        await client.handleServerMessage(
            .capabilityRequest(requestId: "cap-99", capability: "gps/read", args: [])
        )
        await Task.yield()

        if case .capabilityResult(let reqID, let ok, let val, let error) = sentMessages.last {
            XCTAssertEqual(reqID, "cap-99")
            XCTAssertFalse(ok)
            XCTAssertNil(val)
            XCTAssertNotNil(error)
        } else {
            XCTFail("Expected capabilityResult error message")
        }
    }

    // MARK: - Dual Edit-Mode, Popover Geometry, and Presentation Tests

    @MainActor
    func testEditModeSourcesAndMomentaryOptionHoldKeepsSelection() async {
        let client = RefinelDevClient()
        var sentMessages: [ClientMessage] = []
        client.outgoingMessageHandler = { message in
            sentMessages.append(message)
        }

        let snap = makeSampleSnapshot(count: 3)
        await client.handleServerMessage(.snapshot(snapshot: snap, source: "(app CounterApp ...)"))

        XCTAssertFalse(client.isPinnedEditMode)
        XCTAssertFalse(client.isOptionKeyHeld)
        XCTAssertFalse(client.isEditMode)

        // Hold Option to enter momentary edit mode
        client.isOptionKeyHeld = true
        XCTAssertTrue(client.isEditMode)
        XCTAssertFalse(client.isPinnedEditMode)

        // Select a node while holding Option
        client.selectNode("title")
        XCTAssertEqual(client.selectedNodeID, "title")

        // Release Option: returns to Run Mode while preserving selectedNodeID so popover stays open
        client.isOptionKeyHeld = false
        XCTAssertFalse(client.isEditMode)
        XCTAssertEqual(client.selectedNodeID, "title")
        XCTAssertEqual(client.selectedNode?.id, "title")

        // Pin Edit Mode (switch / Cmd+E)
        client.togglePinnedEditMode()
        XCTAssertTrue(client.isPinnedEditMode)
        XCTAssertTrue(client.isEditMode)

        // Option press + release while pinned keeps Edit Mode active
        client.isOptionKeyHeld = true
        XCTAssertTrue(client.isEditMode)
        client.isOptionKeyHeld = false
        XCTAssertTrue(client.isEditMode)

        // Unpin Edit Mode; selection remains open until explicitly dismissed
        client.togglePinnedEditMode()
        XCTAssertFalse(client.isPinnedEditMode)
        XCTAssertFalse(client.isEditMode)
        XCTAssertEqual(client.selectedNodeID, "title")

        // Dismiss inspector cleanly
        client.selectNode(nil)
        XCTAssertNil(client.selectedNodeID)
        await Task.yield()
        XCTAssertEqual(sentMessages.last, .selectNode(nodeId: nil, property: nil, aiRequest: nil))
    }

    func testPopoverAnchorPlacementRightFlipLeftAndClamping() {
        let canvas = CGSize(width: 920, height: 620)
        let popover = CGSize(width: 310, height: 460)
        let spacing: CGFloat = 12
        let margin: CGFloat = 12
        let topMargin: CGFloat = 54

        // 1. Places to the right of an element when space allows
        let centerNode = CGRect(x: 200, y: 240, width: 140, height: 44)
        let rightPlacement = RefinelPopoverLayout.placement(
            anchorFrame: centerNode,
            canvasSize: canvas,
            popoverSize: popover,
            dragOffset: .zero,
            spacing: spacing,
            margin: margin,
            topMargin: topMargin
        )
        XCTAssertEqual(rightPlacement.origin.x, centerNode.maxX + spacing, accuracy: 0.001)
        XCTAssertGreaterThanOrEqual(rightPlacement.origin.y, topMargin)
        XCTAssertLessThanOrEqual(rightPlacement.origin.y + popover.height, canvas.height - margin)
        XCTAssertEqual(rightPlacement.clampedDragOffset, .zero)

        // 2. Flips to the left when right side would overflow canvas width
        let nearRightNode = CGRect(x: 640, y: 240, width: 220, height: 44)
        let leftPlacement = RefinelPopoverLayout.placement(
            anchorFrame: nearRightNode,
            canvasSize: canvas,
            popoverSize: popover,
            dragOffset: .zero,
            spacing: spacing,
            margin: margin,
            topMargin: topMargin
        )
        XCTAssertEqual(leftPlacement.origin.x, nearRightNode.minX - popover.width - spacing, accuracy: 0.001)
        XCTAssertGreaterThanOrEqual(leftPlacement.origin.x, margin)

        // 3. Clamps excessive drag offsets strictly inside visible canvas bounds
        let draggedTopLeft = RefinelPopoverLayout.placement(
            anchorFrame: centerNode,
            canvasSize: canvas,
            popoverSize: popover,
            dragOffset: CGSize(width: -1500, height: -1500),
            spacing: spacing,
            margin: margin,
            topMargin: topMargin
        )
        XCTAssertEqual(draggedTopLeft.origin.x, margin, accuracy: 0.001)
        XCTAssertEqual(draggedTopLeft.origin.y, topMargin, accuracy: 0.001)
        XCTAssertEqual(
            rightPlacement.origin.x + draggedTopLeft.clampedDragOffset.width,
            draggedTopLeft.origin.x,
            accuracy: 0.001
        )

        let draggedBottomRight = RefinelPopoverLayout.placement(
            anchorFrame: centerNode,
            canvasSize: canvas,
            popoverSize: popover,
            dragOffset: CGSize(width: 2000, height: 2000),
            spacing: spacing,
            margin: margin,
            topMargin: topMargin
        )
        XCTAssertEqual(draggedBottomRight.origin.x, canvas.width - popover.width - margin, accuracy: 0.001)
        XCTAssertEqual(draggedBottomRight.origin.y, canvas.height - popover.height - margin, accuracy: 0.001)

        // 4. Clamps safely when neither side fits on a narrow canvas or full-width root node
        let narrowCanvas = CGSize(width: 500, height: 420)
        let narrowPopover = RefinelPopoverLayout.popoverSize(
            canvasSize: narrowCanvas,
            preferredWidth: 310,
            maxHeight: 520,
            margin: margin,
            topMargin: topMargin
        )
        XCTAssertEqual(narrowPopover.width, 310, accuracy: 0.001)
        XCTAssertEqual(narrowPopover.height, narrowCanvas.height - topMargin - margin, accuracy: 0.001)

        let rightEdgeNarrowNode = CGRect(x: 320, y: 150, width: 160, height: 40)
        let clampedNarrow = RefinelPopoverLayout.placement(
            anchorFrame: rightEdgeNarrowNode,
            canvasSize: narrowCanvas,
            popoverSize: narrowPopover,
            spacing: spacing,
            margin: margin,
            topMargin: topMargin
        )
        XCTAssertEqual(clampedNarrow.origin.x, margin, accuracy: 0.001)

        let fullWidthRoot = CGRect(x: 0, y: 0, width: canvas.width, height: canvas.height)
        let rootPlacement = RefinelPopoverLayout.placement(
            anchorFrame: fullWidthRoot,
            canvasSize: canvas,
            popoverSize: popover,
            spacing: spacing,
            margin: margin,
            topMargin: topMargin
        )
        XCTAssertEqual(rootPlacement.origin.x, canvas.width - popover.width - margin, accuracy: 0.001)

        // 5. Fallback with nil anchorFrame stays cleanly inside bounds
        let fallbackPlacement = RefinelPopoverLayout.placement(
            anchorFrame: nil,
            canvasSize: canvas,
            popoverSize: popover,
            spacing: spacing,
            margin: margin,
            topMargin: topMargin
        )
        XCTAssertEqual(fallbackPlacement.origin.x, canvas.width - popover.width - margin, accuracy: 0.001)
        XCTAssertEqual(fallbackPlacement.origin.y, topMargin, accuracy: 0.001)
    }

    @MainActor
    func testInspectorPresentationSwitchingAndColorSchemeCycle() {
        let client = RefinelDevClient()
        XCTAssertEqual(client.inspectorPresentation, .popover)

        client.toggleInspectorPresentation()
        XCTAssertEqual(client.inspectorPresentation, .sidePanel)

        client.toggleInspectorPresentation()
        XCTAssertEqual(client.inspectorPresentation, .popover)

        client.inspectorPresentation = .sidePanel
        XCTAssertEqual(client.inspectorPresentation, .sidePanel)
        XCTAssertEqual(RefinelInspectorPresentation.allCases, [.popover, .sidePanel])

        XCTAssertEqual(RefinelColorSchemePreference.system.next, .light)
        XCTAssertEqual(RefinelColorSchemePreference.light.next, .dark)
        XCTAssertEqual(RefinelColorSchemePreference.dark.next, .system)
    }

    @MainActor
    func testMotionPrimitivesAndBorderlessSegmentedControlConfiguration() {
        let modeOptions = [
            RefinelSegmentedOption(value: "run", title: "操作"),
            RefinelSegmentedOption(value: "edit", title: "編集")
        ]
        XCTAssertEqual(modeOptions.map(\.id), ["run", "edit"])

        var selected: String? = "run"
        let hudSegmented = RefinelSegmentedControl(
            options: modeOptions,
            selection: selected,
            style: .capsule,
            expandsEqually: false
        ) { next in
            selected = next
        }
        XCTAssertEqual(hudSegmented.style, .capsule)
        XCTAssertEqual(hudSegmented.selection, "run")

        // Supports nil selection cleanly when a custom font is active outside preset keywords
        let fontSegmented = RefinelSegmentedControl<String>(
            options: [
                RefinelSegmentedOption(value: "system", title: "System"),
                RefinelSegmentedOption(value: "rounded", title: "Rounded"),
                RefinelSegmentedOption(value: "serif", title: "Serif"),
                RefinelSegmentedOption(value: "mono", title: "Mono")
            ],
            selection: nil,
            style: .rounded(cornerRadius: 9)
        ) { _ in }
        XCTAssertNil(fontSegmented.selection)
        XCTAssertEqual(fontSegmented.style, .rounded(cornerRadius: 9))

        let defaultSpringStyle = RefinelSpringButtonStyle()
        XCTAssertFalse(defaultSpringStyle.isAccent)
        XCTAssertEqual(defaultSpringStyle.pressedScale, 0.965, accuracy: 0.0001)

        let accentSpringStyle = RefinelSpringButtonStyle(shape: Capsule(), isAccent: true)
        XCTAssertTrue(accentSpringStyle.isAccent)

        // Ensure centralized motion tokens resolve cleanly on MainActor
        _ = RefinelMotion.segmentedSpring
        _ = RefinelMotion.pressSpring
        _ = RefinelMotion.popoverPresentationSpring
        _ = RefinelMotion.popoverAnchorSpring
        _ = RefinelMotion.selectionSnappy
        _ = RefinelMotion.toastSpring
        _ = RefinelMotion.comparisonSpring
        _ = RefinelMotion.popoverTransition
        _ = RefinelMotion.selectionPillTransition
        _ = RefinelMotion.toastTransition
        _ = RefinelMotion.comparisonTransition

        let steppedSlider = RefinelSteppedTrackSlider(
            stepCount: 6,
            selectedIndex: 2,
            onStepChanged: { _ in },
            onCommit: { _ in }
        )
        XCTAssertEqual(steppedSlider.stepCount, 6)
        XCTAssertEqual(steppedSlider.selectedIndex, 2)
        XCTAssertEqual(RefinelPopoverLayout.defaultWidth, 336, accuracy: 0.001)
    }

    @MainActor
    func testOptInUITestEnvironmentConfiguration() async {
        // 1. Empty environment must have zero effect on defaults
        let cleanClient = RefinelDevClient()
        cleanClient.applyUITestEnvironment([:])
        XCTAssertEqual(cleanClient.colorSchemeOverride, .system)
        XCTAssertEqual(cleanClient.inspectorPresentation, .popover)
        XCTAssertFalse(cleanClient.isPinnedEditMode)
        XCTAssertNil(cleanClient.selectedNodeID)
        XCTAssertNil(cleanClient.uiTestScrollTarget)

        // 2. Populated UI test environment configures scheme, presentation, scroll target, and deferred selection
        let testClient = RefinelDevClient()
        var sentMessages: [ClientMessage] = []
        testClient.outgoingMessageHandler = { message in
            sentMessages.append(message)
        }

        testClient.applyUITestEnvironment([
            "REFINEL_UI_TEST_SCHEME": "light",
            "REFINEL_UI_TEST_PRESENTATION": "side-panel",
            "REFINEL_UI_TEST_SELECT": "title",
            "REFINEL_UI_TEST_SCROLL_TO": "ai_request"
        ])
        XCTAssertEqual(testClient.colorSchemeOverride, .light)
        XCTAssertEqual(testClient.inspectorPresentation, .sidePanel)
        XCTAssertTrue(testClient.isPinnedEditMode)
        XCTAssertEqual(testClient.uiTestScrollTarget, "ai_request")
        XCTAssertNil(testClient.selectedNodeID)

        // Deferred selection activates automatically upon first snapshot
        let snapshot = makeSampleSnapshot(count: 1)
        await testClient.handleServerMessage(.snapshot(snapshot: snapshot, source: "(app ...)"))
        await Task.yield()
        XCTAssertEqual(testClient.selectedNodeID, "title")
        XCTAssertEqual(sentMessages.last, .selectNode(nodeId: "title", property: nil, aiRequest: nil))

        // Subsequent dismissal is not overridden by future snapshots
        testClient.selectNode(nil)
        await testClient.handleServerMessage(.snapshot(snapshot: snapshot, source: "(app ...)"))
        XCTAssertNil(testClient.selectedNodeID)
    }

    // MARK: - Protocol v7 Tests (Icon, UsageCounts, PreviewPatch, SelectionSync, DragLock, Layout Rewrites)

    func testProtocolV7IconUsageCountsAndLayoutRewritesWireFormat() throws {
        // 1. ResolvedPropValue.icon wire format + SF Symbols mapping
        let iconProp = ResolvedPropValue.icon(name: "copy")
        let iconJSON = try jsonObject(for: iconProp)
        XCTAssertEqual(iconJSON["type"] as? String, "icon")
        XCTAssertEqual(iconJSON["name"] as? String, "copy")
        let decodedIcon = try decoder.decode(ResolvedPropValue.self, from: try encoder.encode(iconProp))
        XCTAssertEqual(decodedIcon, .icon(name: "copy"))

        XCTAssertEqual(RefinelIcons.sfSymbolName(for: "copy"), "doc.on.doc")
        XCTAssertEqual(RefinelIcons.sfSymbolName(for: ":icon/plus"), "plus")
        XCTAssertEqual(RefinelIcons.sfSymbolName(for: "check"), "checkmark")
        XCTAssertEqual(RefinelIcons.sfSymbolName(for: "trash"), "trash")
        XCTAssertEqual(RefinelIcons.sfSymbolName(for: "edit"), "pencil")
        XCTAssertEqual(RefinelIcons.sfSymbolName(for: "search"), "magnifyingglass")
        XCTAssertEqual(RefinelIcons.sfSymbolName(for: "settings"), "gearshape")
        XCTAssertEqual(RefinelIcons.sfSymbolName(for: "close"), "xmark")
        XCTAssertEqual(RefinelIcons.sfSymbolName(for: "arrow-right"), "arrow.right")
        XCTAssertEqual(RefinelIcons.sfSymbolName(for: "sparkles"), "sparkles")
        XCTAssertEqual(RefinelIcons.sfSymbolName(for: "refresh"), "arrow.clockwise")
        XCTAssertEqual(RefinelIcons.sfSymbolName(for: "share"), "square.and.arrow.up")
        XCTAssertEqual(RefinelIcons.sfSymbolName(for: "heart"), "heart")
        XCTAssertEqual(RefinelIcons.sfSymbolName(for: "star"), "star")
        XCTAssertEqual(RefinelIcons.sfSymbolName(for: "info"), "info.circle")

        // 2. TokensSnapshot.usageCounts decodes `usage_counts` and defaults to empty when absent
        let tokensWithUsageJSON = """
        {
            "colors": [{ "name": "primary", "light": "#2563EB", "dark": "#60A5FA" }],
            "spaces": [{ "name": "md", "value": 16 }],
            "radii": [{ "name": "md", "value": 12 }],
            "usage_counts": { ":color/primary": 3, ":space/md": 2 }
        }
        """
        let decodedTokens = try decoder.decode(TokensSnapshot.self, from: Data(tokensWithUsageJSON.utf8))
        XCTAssertEqual(decodedTokens.usageCounts[":color/primary"], 3)
        XCTAssertEqual(decodedTokens.usageCount(forTokenRef: ":color/primary", category: "color", tokenName: "primary"), 3)
        XCTAssertEqual(decodedTokens.usageCount(forTokenRef: ":space/md", category: "space", tokenName: "md"), 2)

        let legacyTokensJSON = """
        {
            "colors": [],
            "spaces": [],
            "radii": []
        }
        """
        let decodedLegacyTokens = try decoder.decode(TokensSnapshot.self, from: Data(legacyTokensJSON.utf8))
        XCTAssertTrue(decodedLegacyTokens.usageCounts.isEmpty)

        // 3. RewriteOp v7 variants (set_node_prop_icon, toggle_stack_axis, move_node)
        let v7Ops: [RewriteOp] = [
            .setNodePropIcon(nodeId: "copy_btn", prop: "icon", iconRef: ":icon/copy"),
            .toggleStackAxis(nodeId: "controls_row"),
            .moveNode(nodeId: "copy_btn", targetParentId: "home", index: 1)
        ]
        for op in v7Ops {
            let roundtripped = try decoder.decode(RewriteOp.self, from: try encoder.encode(op))
            XCTAssertEqual(roundtripped, op)
        }

        let iconOpJSON = try jsonObject(for: v7Ops[0])
        XCTAssertEqual(iconOpJSON["op"] as? String, "set_node_prop_icon")
        XCTAssertEqual(iconOpJSON["node_id"] as? String, "copy_btn")
        XCTAssertEqual(iconOpJSON["prop"] as? String, "icon")
        XCTAssertEqual(iconOpJSON["icon_ref"] as? String, ":icon/copy")

        let toggleOpJSON = try jsonObject(for: v7Ops[1])
        XCTAssertEqual(toggleOpJSON["op"] as? String, "toggle_stack_axis")
        XCTAssertEqual(toggleOpJSON["node_id"] as? String, "controls_row")

        let moveOpJSON = try jsonObject(for: v7Ops[2])
        XCTAssertEqual(moveOpJSON["op"] as? String, "move_node")
        XCTAssertEqual(moveOpJSON["node_id"] as? String, "copy_btn")
        XCTAssertEqual(moveOpJSON["target_parent_id"] as? String, "home")
        XCTAssertEqual(moveOpJSON["index"] as? Int, 1)
    }

    func testProtocolV7PreviewPatchSelectionSyncAndDragLockWireFormat() throws {
        let overlay = RefinelPreviewOverlay(
            nodeOverrides: [
                "title": [
                    "size": .number(value: 36),
                    "icon": .icon(name: "sparkles")
                ]
            ],
            colorTokenOverrides: [
                "primary": RefinelColorPair(light: "#10B981", dark: "#34D399")
            ],
            numberTokenOverrides: [
                "space/md": 24
            ]
        )

        // Verify ClientMessage v7 wire format (flattened PreviewOverlay!)
        let clientMessages: [ClientMessage] = [
            .previewPatch(overlay),
            .clearPreview,
            .setDragLock(active: true),
            .setDragLock(active: false)
        ]
        for message in clientMessages {
            let roundtripped = try decoder.decode(ClientMessage.self, from: try encoder.encode(message))
            XCTAssertEqual(roundtripped, message)
        }

        let clientPatchJSON = try jsonObject(for: ClientMessage.previewPatch(overlay))
        XCTAssertEqual(clientPatchJSON["type"] as? String, "preview_patch")
        XCTAssertNotNil(clientPatchJSON["node_overrides"])
        XCTAssertNotNil(clientPatchJSON["color_token_overrides"])
        XCTAssertNotNil(clientPatchJSON["number_token_overrides"])
        XCTAssertNil(clientPatchJSON["overlay"])

        let dragLockJSON = try jsonObject(for: ClientMessage.setDragLock(active: true))
        XCTAssertEqual(dragLockJSON["type"] as? String, "set_drag_lock")
        XCTAssertEqual(dragLockJSON["active"] as? Bool, true)

        let clearClientJSON = try jsonObject(for: ClientMessage.clearPreview)
        XCTAssertEqual(clearClientJSON["type"] as? String, "clear_preview")

        // Verify ServerMessage v7 wire format
        let selection = RefinelSelectionState(
            nodeId: "copy_btn",
            nodeKind: "button",
            screen: "Home",
            property: "bg",
            aiRequest: "Make it rounder",
            props: [
                ResolvedProp(
                    name: "icon",
                    value: .icon(name: "copy"),
                    provenance: .literal(source: ":icon/copy")
                )
            ]
        )
        let serverMessages: [ServerMessage] = [
            .previewPatch(overlay),
            .clearPreview,
            .selectionSync(selection: selection),
            .selectionSync(selection: nil),
            .dragLockState(active: true)
        ]
        for message in serverMessages {
            let roundtripped = try decoder.decode(ServerMessage.self, from: try encoder.encode(message))
            XCTAssertEqual(roundtripped, message)
        }

        let selectionSyncJSON = try jsonObject(for: ServerMessage.selectionSync(selection: selection))
        XCTAssertEqual(selectionSyncJSON["type"] as? String, "selection_sync")
        let selDict = try XCTUnwrap(selectionSyncJSON["selection"] as? [String: Any])
        XCTAssertEqual(selDict["node_id"] as? String, "copy_btn")
        XCTAssertEqual(selDict["node_kind"] as? String, "button")

        let dragStateJSON = try jsonObject(for: ServerMessage.dragLockState(active: true))
        XCTAssertEqual(dragStateJSON["type"] as? String, "drag_lock_state")
        XCTAssertEqual(dragStateJSON["active"] as? Bool, true)
    }

    @MainActor
    func testClientRemotePreviewPatchSelectionSyncDragLockAndLayoutRewrites() async {
        let client = RefinelDevClient()
        var sent: [ClientMessage] = []
        client.outgoingMessageHandler = { message in
            sent.append(message)
        }

        let snapshot = makeSampleSnapshot(count: 9)
        await client.handleServerMessage(.snapshot(snapshot: snapshot, source: "(app CounterApp ...)"))
        XCTAssertEqual(client.snapshot?.state["count"], .int(9))

        // 1. Incoming PreviewPatch updates effective props at 60fps WITHOUT losing runtime state
        let remoteOverlay = RefinelPreviewOverlay(
            nodeOverrides: [
                "title": ["size": .number(value: 42)]
            ],
            colorTokenOverrides: [
                "primary": RefinelColorPair(light: "#7C3AED", dark: "#A78BFA")
            ],
            numberTokenOverrides: [
                "space/md": 32
            ]
        )
        await client.handleServerMessage(.previewPatch(remoteOverlay))

        if let title = client.snapshot?.tree.findNode(id: "title"),
           let copyBtn = client.snapshot?.tree.findNode(id: "copy_btn"),
           let home = client.snapshot?.tree.findNode(id: "home") {
            XCTAssertEqual(client.effectiveProps(for: title)["size"], .number(value: 42))
            XCTAssertEqual(client.effectiveProps(for: copyBtn)["bg"], .color(light: "#7C3AED", dark: "#A78BFA"))
            XCTAssertEqual(client.effectiveProps(for: home)["gap"], .number(value: 32))
        } else {
            XCTFail("Expected sample tree nodes")
        }
        // Runtime state remains preserved!
        XCTAssertEqual(client.snapshot?.state["count"], .int(9))

        // Local override takes precedence over remote override
        client.setLiveNodePropOverride(nodeID: "title", prop: "size", value: .number(value: 50))
        if let title = client.snapshot?.tree.findNode(id: "title") {
            XCTAssertEqual(client.effectiveProps(for: title)["size"], .number(value: 50))
        }

        // ClearPreview clears remote overrides without disturbing runtime state
        await client.handleServerMessage(.clearPreview)
        XCTAssertTrue(client.remotePreviewOverrides.isEmpty)
        if let copyBtn = client.snapshot?.tree.findNode(id: "copy_btn") {
            XCTAssertEqual(client.effectiveProps(for: copyBtn)["bg"], .color(light: "#2563EB", dark: "#60A5FA"))
        }
        XCTAssertEqual(client.snapshot?.state["count"], .int(9))

        // 2. SelectionSync updates selection cleanly without echoing .selectNode back
        let synced = RefinelSelectionState(
            nodeId: "copy_btn",
            nodeKind: "button",
            screen: "Home",
            property: "bg",
            aiRequest: nil,
            props: []
        )
        await client.handleServerMessage(.selectionSync(selection: synced))
        await Task.yield()
        XCTAssertEqual(client.selectedNodeID, "copy_btn")
        XCTAssertEqual(client.selectedProperty, "bg")
        XCTAssertTrue(sent.isEmpty)

        await client.handleServerMessage(.selectionSync(selection: nil))
        XCTAssertNil(client.selectedNodeID)
        XCTAssertNil(client.selectedProperty)

        // 3. DragLock (remote + local) and live previewPatch broadcast
        await client.handleServerMessage(.dragLockState(active: true))
        XCTAssertTrue(client.isRemoteDragLocked)
        XCTAssertTrue(client.isDragLocked)
        await client.handleServerMessage(.dragLockState(active: false))
        XCTAssertFalse(client.isRemoteDragLocked)

        client.setDragLock(true)
        client.setDragLock(true) // deduped
        client.setLiveNodePropOverride(nodeID: "title", prop: "size", value: .number(value: 38), broadcast: true)
        client.setDragLock(false)
        await Task.yield()

        XCTAssertEqual(sent.filter { $0 == .setDragLock(active: true) }.count, 1)
        XCTAssertEqual(sent.filter { $0 == .setDragLock(active: false) }.count, 1)
        XCTAssertTrue(sent.contains { message in
            if case .previewPatch(let overlay) = message {
                return overlay.nodeOverrides["title"]?["size"] == .number(value: 38)
            }
            return false
        })

        // 4. Layout rewrite helpers (ToggleStackAxis & MoveNode)
        client.toggleStackAxis(nodeID: "home")
        client.moveNode(nodeID: "copy_btn", targetParentID: "home", index: 0)
        await Task.yield()

        XCTAssertTrue(sent.contains(.commitEdit(ops: [.toggleStackAxis(nodeId: "home")])))
        XCTAssertTrue(sent.contains(.commitEdit(ops: [.moveNode(nodeId: "copy_btn", targetParentId: "home", index: 0)])))
    }

    // MARK: - List Rendering (`for`), `source_id`, and Resolved Action Arguments

    @MainActor
    func testForRenderTreeSourceIdEditableNodeIdAndActionArgs() async throws {
        // 1. ResolvedPropValue.action with 0 args omits "args" key and defaults to []
        let zeroArgAction = ResolvedPropValue.action(name: "increment")
        let zeroArgJSON = try jsonObject(for: zeroArgAction)
        XCTAssertEqual(zeroArgJSON["type"] as? String, "action")
        XCTAssertEqual(zeroArgJSON["name"] as? String, "increment")
        XCTAssertFalse(zeroArgJSON.keys.contains("args"))
        let decodedZeroArg = try decoder.decode(
            ResolvedPropValue.self,
            from: Data(#"{"type":"action","name":"increment"}"#.utf8)
        )
        XCTAssertEqual(decodedZeroArg, .action(name: "increment", args: []))

        // 2. ResolvedPropValue.action with args encodes/decodes exact Rust wire format
        let toggleAction = ResolvedPropValue.action(
            name: "toggle-task",
            args: [
                .int(42),
                .enumValue(enumName: "Filter", variant: "Active", payload: nil)
            ]
        )
        let toggleActionJSON = try jsonObject(for: toggleAction)
        XCTAssertEqual(toggleActionJSON["type"] as? String, "action")
        XCTAssertEqual(toggleActionJSON["name"] as? String, "toggle-task")
        let encodedArgs = try XCTUnwrap(toggleActionJSON["args"] as? [[String: Any]])
        XCTAssertEqual(encodedArgs.count, 2)
        XCTAssertEqual(encodedArgs[0]["type"] as? String, "int")
        XCTAssertEqual(encodedArgs[0]["value"] as? Int, 42)
        XCTAssertEqual(encodedArgs[1]["type"] as? String, "enum")
        XCTAssertEqual(
            try decoder.decode(ResolvedPropValue.self, from: try encoder.encode(toggleAction)),
            toggleAction
        )

        // 3. RenderNode.source_id omitted when nil, encoded when present, preserved across patches
        let plainNode = RenderNode(id: "header", kind: "text")
        XCTAssertNil(plainNode.sourceId)
        XCTAssertEqual(plainNode.editableNodeId, "header")
        let plainNodeJSON = try jsonObject(for: plainNode)
        XCTAssertFalse(plainNodeJSON.keys.contains("source_id"))

        // 4. Full "for" render tree decoded verbatim from Rust wire format
        let forTreeJSON = """
        {
            "id": "home",
            "kind": "vstack",
            "props": [],
            "children": [
                {
                    "id": "task_list",
                    "kind": "for",
                    "props": [],
                    "children": [
                        {
                            "id": "task_row#1",
                            "source_id": "task_row",
                            "kind": "hstack",
                            "props": [
                                {
                                    "name": "gap",
                                    "value": { "type": "number", "value": 12 },
                                    "provenance": { "kind": "literal", "source": "12" }
                                }
                            ],
                            "children": [
                                {
                                    "id": "toggle_btn#1",
                                    "source_id": "toggle_btn",
                                    "kind": "button",
                                    "props": [
                                        {
                                            "name": "label",
                                            "value": { "type": "string", "value": "Toggle" },
                                            "provenance": { "kind": "literal", "source": "\\"Toggle\\"" }
                                        },
                                        {
                                            "name": "on-tap",
                                            "value": {
                                                "type": "action",
                                                "name": "toggle-task",
                                                "args": [{ "type": "int", "value": 1 }]
                                            },
                                            "provenance": { "kind": "literal", "source": "(call toggle-task (. task id))" }
                                        }
                                    ],
                                    "children": []
                                }
                            ]
                        },
                        {
                            "id": "task_row#2",
                            "source_id": "task_row",
                            "kind": "hstack",
                            "props": [
                                {
                                    "name": "gap",
                                    "value": { "type": "number", "value": 12 },
                                    "provenance": { "kind": "literal", "source": "12" }
                                }
                            ],
                            "children": []
                        }
                    ]
                }
            ]
        }
        """

        let tree = try decoder.decode(RenderNode.self, from: Data(forTreeJSON.utf8))
        let roundtrippedTree = try decoder.decode(RenderNode.self, from: try encoder.encode(tree))
        XCTAssertEqual(roundtrippedTree, tree)

        let forNode = try XCTUnwrap(tree.findNode(id: "task_list"))
        XCTAssertEqual(forNode.kind, "for")
        XCTAssertNil(forNode.sourceId)
        XCTAssertEqual(forNode.children.count, 2)

        let row1 = try XCTUnwrap(tree.findNode(id: "task_row#1"))
        let row2 = try XCTUnwrap(tree.findNode(id: "task_row#2"))
        XCTAssertEqual(row1.sourceId, "task_row")
        XCTAssertEqual(row1.editableNodeId, "task_row")
        XCTAssertEqual(row2.sourceId, "task_row")
        XCTAssertEqual(row2.editableNodeId, "task_row")

        let row1JSON = try jsonObject(for: row1)
        XCTAssertEqual(row1JSON["source_id"] as? String, "task_row")

        let toggleBtn = try XCTUnwrap(tree.findNode(id: "toggle_btn#1"))
        XCTAssertEqual(toggleBtn.sourceId, "toggle_btn")
        XCTAssertEqual(toggleBtn.editableNodeId, "toggle_btn")
        XCTAssertEqual(
            toggleBtn.prop(named: "on-tap")?.value,
            .action(name: "toggle-task", args: [.int(1)])
        )

        // Patching preserves sourceId
        let patchedTree = tree.applyingPatches([
            "task_row#1": NodePatch(
                id: "task_row#1",
                props: [
                    ResolvedProp(name: "gap", value: .number(value: 20), provenance: .literal(source: "20"))
                ]
            )
        ])
        XCTAssertEqual(patchedTree.findNode(id: "task_row#1")?.sourceId, "task_row")
        XCTAssertEqual(patchedTree.findNode(id: "task_row#1")?.prop(named: "gap")?.value, .number(value: 20))

        // Client resolves rendered loop IDs to template editableNodeId on commit & shares template live overrides
        let client = RefinelDevClient()
        var sent: [ClientMessage] = []
        client.outgoingMessageHandler = { message in
            sent.append(message)
        }
        let snapshot = RuntimeSnapshot(
            appName: "TasksApp",
            screen: "Home",
            tokens: TokensSnapshot(),
            capabilities: [],
            state: [:],
            tree: tree,
            revision: 1
        )
        await client.handleServerMessage(.snapshot(snapshot: snapshot, source: "(app TasksApp ...)"))

        client.setLiveNodePropOverride(nodeID: row1.editableNodeId, prop: "gap", value: .number(value: 24))
        XCTAssertEqual(client.effectiveProps(for: row1)["gap"], .number(value: 24))
        XCTAssertEqual(client.effectiveProps(for: row2)["gap"], .number(value: 24))

        client.commitEdit(ops: [.setNodePropLiteral(nodeId: "task_row#1", prop: "gap", value: .int(24))])
        client.toggleStackAxis(nodeID: "task_row#2")
        await Task.yield()

        XCTAssertTrue(sent.contains(.commitEdit(ops: [.setNodePropLiteral(nodeId: "task_row", prop: "gap", value: .int(24))])))
        XCTAssertTrue(sent.contains(.commitEdit(ops: [.toggleStackAxis(nodeId: "task_row")])))
    }

    @MainActor
    func testNonEditingRendererStillAppliesRemotePreviewPatches() async throws {
        let client = RefinelDevClient()
        let snapshot = makeSampleSnapshot(count: 4)
        await client.handleServerMessage(.snapshot(snapshot: snapshot, source: "(app CounterApp ...)"))

        let titleNode = try XCTUnwrap(client.snapshot?.tree.findNode(id: "title"))
        let copyBtn = try XCTUnwrap(client.snapshot?.tree.findNode(id: "copy_btn"))

        let remoteOverlay = RefinelPreviewOverlay(
            nodeOverrides: [
                "title": ["size": .number(value: 40)]
            ],
            colorTokenOverrides: [
                "primary": RefinelColorPair(light: "#16A34A", dark: "#4ADE80")
            ],
            numberTokenOverrides: [:]
        )
        await client.handleServerMessage(.previewPatch(remoteOverlay))

        // Runtime mode (allowEditing: false) keeps 60fps remote PreviewPatch rendering active
        let runtimeTitleRenderer = RefinelNodeRenderer(
            node: titleNode,
            client: client,
            isRoot: false,
            allowEditing: false
        )
        XCTAssertFalse(runtimeTitleRenderer.allowEditing)
        XCTAssertTrue(runtimeTitleRenderer.applyPreviewOverrides)
        XCTAssertEqual(runtimeTitleRenderer.resolvedProps["size"], .number(value: 40))

        let runtimeButtonRenderer = RefinelNodeRenderer(
            node: copyBtn,
            client: client,
            isRoot: false,
            allowEditing: false
        )
        XCTAssertEqual(
            runtimeButtonRenderer.resolvedProps["bg"],
            .color(light: "#16A34A", dark: "#4ADE80")
        )

        // Comparison variant renderer (applyPreviewOverrides: false) isolates variant snapshots
        let variantTitleRenderer = RefinelNodeRenderer(
            node: titleNode,
            client: client,
            isRoot: false,
            allowEditing: false,
            applyPreviewOverrides: false
        )
        XCTAssertFalse(variantTitleRenderer.applyPreviewOverrides)
        XCTAssertEqual(variantTitleRenderer.resolvedProps["size"], .number(value: 28))

        // Clearing preview restores base props without disturbing runtime state
        await client.handleServerMessage(.clearPreview)
        XCTAssertEqual(runtimeTitleRenderer.resolvedProps["size"], .number(value: 28))
        XCTAssertEqual(client.snapshot?.state["count"], .int(4))
    }

    // MARK: - Fixtures

    private func jsonObject<T: Encodable>(for value: T) throws -> [String: Any] {
        let data = try encoder.encode(value)
        let raw = try JSONSerialization.jsonObject(with: data)
        return try XCTUnwrap(raw as? [String: Any])
    }

    private func makeSampleSnapshot(count: Int64) -> RuntimeSnapshot {
        let tokens = TokensSnapshot(
            colors: [
                ColorTokenSnapshot(name: "bg", light: "#F8FAFC", dark: "#0F172A"),
                ColorTokenSnapshot(name: "surface", light: "#FFFFFF", dark: "#1E293B"),
                ColorTokenSnapshot(name: "primary", light: "#2563EB", dark: "#60A5FA"),
                ColorTokenSnapshot(name: "on-accent", light: "#FFFFFF", dark: "#0F172A")
            ],
            spaces: [
                NumberTokenSnapshot(name: "sm", value: 8),
                NumberTokenSnapshot(name: "md", value: 16),
                NumberTokenSnapshot(name: "lg", value: 24)
            ],
            radii: [
                NumberTokenSnapshot(name: "md", value: 12)
            ]
        )

        let tree = RenderNode(
            id: "home",
            kind: "vstack",
            props: [
                ResolvedProp(
                    name: "gap",
                    value: .number(value: 16),
                    provenance: .token(tokenRef: ":space/md", category: "space", tokenName: "md")
                ),
                ResolvedProp(
                    name: "padding",
                    value: .number(value: 24),
                    provenance: .token(tokenRef: ":space/lg", category: "space", tokenName: "lg")
                ),
                ResolvedProp(
                    name: "bg",
                    value: .color(light: "#F8FAFC", dark: "#0F172A"),
                    provenance: .token(tokenRef: ":color/bg", category: "color", tokenName: "bg")
                )
            ],
            children: [
                RenderNode(
                    id: "title",
                    kind: "text",
                    props: [
                        ResolvedProp(
                            name: "value",
                            value: .string(value: "Count: \(count)"),
                            provenance: .expression(source: "(str \"Count: \" count)")
                        ),
                        ResolvedProp(
                            name: "size",
                            value: .number(value: 28),
                            provenance: .literal(source: "28")
                        ),
                        ResolvedProp(
                            name: "weight",
                            value: .keyword(value: "bold"),
                            provenance: .literal(source: ":bold")
                        )
                    ]
                ),
                RenderNode(
                    id: "accent_dot",
                    kind: "box",
                    props: [
                        ResolvedProp(
                            name: "bg",
                            value: .color(light: "#2563EB", dark: "#60A5FA"),
                            provenance: .token(tokenRef: ":color/primary", category: "color", tokenName: "primary")
                        )
                    ]
                ),
                RenderNode(
                    id: "copy_btn",
                    kind: "button",
                    props: [
                        ResolvedProp(
                            name: "label",
                            value: .string(value: "Copy"),
                            provenance: .literal(source: "\"Copy\"")
                        ),
                        ResolvedProp(
                            name: "bg",
                            value: .color(light: "#2563EB", dark: "#60A5FA"),
                            provenance: .token(tokenRef: ":color/primary", category: "color", tokenName: "primary")
                        ),
                        ResolvedProp(
                            name: "on-tap",
                            value: .action(name: "copy-count"),
                            provenance: .literal(source: "(call copy-count)")
                        )
                    ]
                )
            ]
        )

        return RuntimeSnapshot(
            appName: "CounterApp",
            screen: "Home",
            tokens: tokens,
            capabilities: ["clipboard/copy"],
            state: [
                "count": .int(count),
                "copied": .bool(false)
            ],
            tree: tree,
            revision: 1
        )
    }
}
