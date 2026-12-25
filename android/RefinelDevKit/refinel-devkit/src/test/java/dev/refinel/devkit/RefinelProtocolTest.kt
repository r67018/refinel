package dev.refinel.devkit

import dev.refinel.devkit.capabilities.MockClipboardCapability
import dev.refinel.devkit.protocol.ClientMessage
import dev.refinel.devkit.protocol.ColorTokenSnapshot
import dev.refinel.devkit.protocol.RefinelColorPair
import dev.refinel.devkit.protocol.RefinelJson
import dev.refinel.devkit.protocol.RefinelPreviewOverlay
import dev.refinel.devkit.protocol.RefinelRgba
import dev.refinel.devkit.protocol.RefinelSelectionState
import dev.refinel.devkit.protocol.LiteralValue
import dev.refinel.devkit.protocol.NodePatch
import dev.refinel.devkit.protocol.NumberTokenSnapshot
import dev.refinel.devkit.protocol.PropProvenance
import dev.refinel.devkit.protocol.RenderDiff
import dev.refinel.devkit.protocol.RenderNode
import dev.refinel.devkit.protocol.ResolvedProp
import dev.refinel.devkit.protocol.ResolvedPropValue
import dev.refinel.devkit.protocol.RewriteOp
import dev.refinel.devkit.protocol.RuntimeSnapshot
import dev.refinel.devkit.protocol.RuntimeValue
import dev.refinel.devkit.protocol.ServerMessage
import dev.refinel.devkit.protocol.TokenCategory
import dev.refinel.devkit.protocol.TokensSnapshot
import dev.refinel.devkit.protocol.VariantSnapshot
import dev.refinel.devkit.renderer.RefinelIcons
import dev.refinel.devkit.transport.RefinelDevClient
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class RefinelProtocolTest {
    @Test
    fun runtimeValueRoundtripAndWireFormat() {
        val values = listOf(
            RuntimeValue.IntVal(42),
            RuntimeValue.FloatVal(1.5),
            RuntimeValue.BoolVal(true),
            RuntimeValue.StringVal("Count: 42"),
            RuntimeValue.UnitVal,
        )
        for (value in values) {
            val encoded = RefinelJson.encodeToString<RuntimeValue>(value)
            val decoded = RefinelJson.decodeFromString<RuntimeValue>(encoded)
            assertEquals(value, decoded)
        }

        val strObj = RefinelJson.parseToJsonElement(
            RefinelJson.encodeToString<RuntimeValue>(RuntimeValue.StringVal("hello"))
        ).jsonObject
        assertEquals("string", strObj["type"]?.jsonPrimitive?.content)
        assertEquals("hello", strObj["value"]?.jsonPrimitive?.content)

        val unitObj = RefinelJson.parseToJsonElement(
            RefinelJson.encodeToString<RuntimeValue>(RuntimeValue.UnitVal)
        ).jsonObject
        assertEquals("unit", unitObj["type"]?.jsonPrimitive?.content)
        assertNull(unitObj["value"])
    }

    @Test
    fun compoundRuntimeValueWireFormatAndRoundtrip() {
        val taskRecord = RuntimeValue.RecordVal(
            typeName = "Task",
            fields = mapOf(
                "id" to RuntimeValue.IntVal(1),
                "title" to RuntimeValue.StringVal("Ship pure functions"),
                "priority" to RuntimeValue.IntVal(2),
                "done" to RuntimeValue.BoolVal(false),
            ),
        )
        val filterAll = RuntimeValue.EnumVal(enumName = "Filter", variant = "All", payload = null)
        val tooLongErr = RuntimeValue.EnumVal(
            enumName = "ValidationError",
            variant = "TooLong",
            payload = RuntimeValue.IntVal(100),
        )
        val enumWithOptionNonePayload = RuntimeValue.EnumVal(
            enumName = "Wrapper",
            variant = "Boxed",
            payload = RuntimeValue.OptionVal(null),
        )
        val optNone = RuntimeValue.OptionVal(null)
        val optSome = RuntimeValue.OptionVal(RuntimeValue.StringVal("hello"))
        val optNestedNone = RuntimeValue.OptionVal(RuntimeValue.OptionVal(null))
        val resOk = RuntimeValue.ResultVal(ok = true, value = RuntimeValue.StringVal("valid"))
        val resErr = RuntimeValue.ResultVal(ok = false, value = tooLongErr)
        val emptyList = RuntimeValue.ListVal(emptyList())
        val taskList = RuntimeValue.ListVal(listOf(taskRecord, filterAll, optNone, resErr))

        val values: List<RuntimeValue> = listOf(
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
            resErr,
        )

        // 1. Roundtrip all compound variants through RefinelJson
        for (value in values) {
            val encoded = RefinelJson.encodeToString<RuntimeValue>(value)
            val decoded = RefinelJson.decodeFromString<RuntimeValue>(encoded)
            assertEquals(value, decoded)
        }

        // 2. Exact Rust serde JSON wire format checks
        val emptyListObj = RefinelJson.parseToJsonElement(
            RefinelJson.encodeToString<RuntimeValue>(emptyList)
        ).jsonObject
        assertEquals("list", emptyListObj["type"]?.jsonPrimitive?.content)
        assertTrue(emptyListObj["value"]?.jsonArray?.isEmpty() == true)

        val recordObj = RefinelJson.parseToJsonElement(
            RefinelJson.encodeToString<RuntimeValue>(taskRecord)
        ).jsonObject
        assertEquals("record", recordObj["type"]?.jsonPrimitive?.content)
        val recordVal = recordObj["value"]!!.jsonObject
        assertEquals("Task", recordVal["type_name"]?.jsonPrimitive?.content)
        val fieldsObj = recordVal["fields"]!!.jsonObject
        assertEquals("int", fieldsObj["id"]?.jsonObject?.get("type")?.jsonPrimitive?.content)
        assertEquals(1L, fieldsObj["id"]?.jsonObject?.get("value")?.jsonPrimitive?.long)
        assertEquals("string", fieldsObj["title"]?.jsonObject?.get("type")?.jsonPrimitive?.content)
        assertEquals("Ship pure functions", fieldsObj["title"]?.jsonObject?.get("value")?.jsonPrimitive?.content)

        // Enum without payload MUST omit "payload" key (matching Rust skip_serializing_if)
        val enumUnitObj = RefinelJson.parseToJsonElement(
            RefinelJson.encodeToString<RuntimeValue>(filterAll)
        ).jsonObject
        assertEquals("enum", enumUnitObj["type"]?.jsonPrimitive?.content)
        val enumUnitVal = enumUnitObj["value"]!!.jsonObject
        assertEquals("Filter", enumUnitVal["enum_name"]?.jsonPrimitive?.content)
        assertEquals("All", enumUnitVal["variant"]?.jsonPrimitive?.content)
        assertFalse("payload" in enumUnitVal)

        // Enum with payload includes "payload"
        val enumPayloadObj = RefinelJson.parseToJsonElement(
            RefinelJson.encodeToString<RuntimeValue>(tooLongErr)
        ).jsonObject
        assertEquals("enum", enumPayloadObj["type"]?.jsonPrimitive?.content)
        val enumPayloadVal = enumPayloadObj["value"]!!.jsonObject
        assertEquals("ValidationError", enumPayloadVal["enum_name"]?.jsonPrimitive?.content)
        assertEquals("TooLong", enumPayloadVal["variant"]?.jsonPrimitive?.content)
        val innerPayload = enumPayloadVal["payload"]!!.jsonObject
        assertEquals("int", innerPayload["type"]?.jsonPrimitive?.content)
        assertEquals(100L, innerPayload["value"]?.jsonPrimitive?.long)

        // Enum whose payload is Option(None) keeps "payload" key with {"type":"option","value":null}
        val enumOptObj = RefinelJson.parseToJsonElement(
            RefinelJson.encodeToString<RuntimeValue>(enumWithOptionNonePayload)
        ).jsonObject
        val enumOptInner = enumOptObj["value"]!!.jsonObject["payload"]!!.jsonObject
        assertEquals("option", enumOptInner["type"]?.jsonPrimitive?.content)
        assertEquals(JsonNull, enumOptInner["value"])

        // Option(null) MUST explicitly encode "value": null
        val optNoneObj = RefinelJson.parseToJsonElement(
            RefinelJson.encodeToString<RuntimeValue>(optNone)
        ).jsonObject
        assertEquals("option", optNoneObj["type"]?.jsonPrimitive?.content)
        assertTrue("value" in optNoneObj)
        assertEquals(JsonNull, optNoneObj["value"])

        // Option(Some) encodes inner RuntimeValue under "value"
        val optSomeObj = RefinelJson.parseToJsonElement(
            RefinelJson.encodeToString<RuntimeValue>(optSome)
        ).jsonObject
        assertEquals("option", optSomeObj["type"]?.jsonPrimitive?.content)
        val optSomeVal = optSomeObj["value"]!!.jsonObject
        assertEquals("string", optSomeVal["type"]?.jsonPrimitive?.content)
        assertEquals("hello", optSomeVal["value"]?.jsonPrimitive?.content)

        // Nested Option(Some(Option(None)))
        val optNestedObj = RefinelJson.parseToJsonElement(
            RefinelJson.encodeToString<RuntimeValue>(optNestedNone)
        ).jsonObject
        assertEquals("option", optNestedObj["type"]?.jsonPrimitive?.content)
        val optNestedInner = optNestedObj["value"]!!.jsonObject
        assertEquals("option", optNestedInner["type"]?.jsonPrimitive?.content)
        assertEquals(JsonNull, optNestedInner["value"])

        // Result ok / err
        val resOkObj = RefinelJson.parseToJsonElement(
            RefinelJson.encodeToString<RuntimeValue>(resOk)
        ).jsonObject
        assertEquals("result", resOkObj["type"]?.jsonPrimitive?.content)
        val resOkVal = resOkObj["value"]!!.jsonObject
        assertEquals(true, resOkVal["ok"]?.jsonPrimitive?.boolean)
        assertEquals("string", resOkVal["value"]?.jsonObject?.get("type")?.jsonPrimitive?.content)
        assertEquals("valid", resOkVal["value"]?.jsonObject?.get("value")?.jsonPrimitive?.content)

        val resErrObj = RefinelJson.parseToJsonElement(
            RefinelJson.encodeToString<RuntimeValue>(resErr)
        ).jsonObject
        assertEquals("result", resErrObj["type"]?.jsonPrimitive?.content)
        val resErrVal = resErrObj["value"]!!.jsonObject
        assertEquals(false, resErrVal["ok"]?.jsonPrimitive?.boolean)
        assertEquals("enum", resErrVal["value"]?.jsonObject?.get("type")?.jsonPrimitive?.content)

        // 3. Verbatim Rust serde JSON decoding (including optional null payload on enum)
        val rustFixtures: List<Pair<String, RuntimeValue>> = listOf(
            """{"type":"list","value":[{"type":"int","value":1},{"type":"string","value":"a"}]}""" to
                RuntimeValue.ListVal(listOf(RuntimeValue.IntVal(1), RuntimeValue.StringVal("a"))),
            """{"type":"record","value":{"type_name":"Task","fields":{"done":{"type":"bool","value":false},"id":{"type":"int","value":1},"priority":{"type":"int","value":2},"title":{"type":"string","value":"Ship pure functions"}}}}""" to
                taskRecord,
            """{"type":"enum","value":{"enum_name":"Filter","variant":"All"}}""" to
                filterAll,
            """{"type":"enum","value":{"enum_name":"Filter","variant":"All","payload":null}}""" to
                filterAll,
            """{"type":"enum","value":{"enum_name":"ValidationError","variant":"TooLong","payload":{"type":"int","value":100}}}""" to
                tooLongErr,
            """{"type":"option","value":null}""" to
                optNone,
            """{"type":"option","value":{"type":"string","value":"hello"}}""" to
                optSome,
            """{"type":"result","value":{"ok":true,"value":{"type":"string","value":"valid"}}}""" to
                resOk,
            """{"type":"result","value":{"ok":false,"value":{"type":"enum","value":{"enum_name":"ValidationError","variant":"TooLong","payload":{"type":"int","value":100}}}}}""" to
                resErr,
        )
        for ((rawJson, expected) in rustFixtures) {
            assertEquals(expected, RefinelJson.decodeFromString<RuntimeValue>(rawJson))
        }

        // 4. Compound values embedded in ClientMessage / RenderDiff roundtrip cleanly
        val setStateMsg: ClientMessage = ClientMessage.SetState("tasks", taskList)
        assertEquals(
            setStateMsg,
            RefinelJson.decodeFromString<ClientMessage>(RefinelJson.encodeToString(setStateMsg)),
        )
        val diff = RenderDiff(
            revision = 4,
            stateChanges = mapOf(
                "tasks" to taskList,
                "filter" to filterAll,
                "selected" to optNone,
                "last_result" to resErr,
            ),
        )
        assertEquals(
            diff,
            RefinelJson.decodeFromString<RenderDiff>(RefinelJson.encodeToString(diff)),
        )

        // 5. displayString and stringValue helpers
        assertEquals(
            """[1, "a"]""",
            RuntimeValue.ListVal(listOf(RuntimeValue.IntVal(1), RuntimeValue.StringVal("a"))).displayString,
        )
        assertEquals("Filter/All", filterAll.displayString)
        assertEquals("ValidationError/TooLong(100)", tooLongErr.displayString)
        assertEquals("none", optNone.displayString)
        assertEquals("""some("hello")""", optSome.displayString)
        assertEquals("""ok("valid")""", resOk.displayString)
        assertEquals("err(ValidationError/TooLong(100))", resErr.displayString)
        assertEquals(
            "Point(x: 1, y: 2)",
            RuntimeValue.RecordVal(
                typeName = "Point",
                fields = mapOf("y" to RuntimeValue.IntVal(2), "x" to RuntimeValue.IntVal(1)),
            ).displayString,
        )
        assertNull(taskList.stringValue)
        assertNull(taskRecord.stringValue)
        assertNull(filterAll.stringValue)
        assertNull(optNone.stringValue)
        assertNull(resOk.stringValue)
    }

    @Test
    fun resolvedPropValueStateBindAndIconRoundtrip() {
        val iconProp: ResolvedPropValue = ResolvedPropValue.Icon("copy")
        val iconEncoded = RefinelJson.encodeToString(iconProp)
        val iconObj = RefinelJson.parseToJsonElement(iconEncoded).jsonObject
        assertEquals("icon", iconObj["type"]?.jsonPrimitive?.content)
        assertEquals("copy", iconObj["name"]?.jsonPrimitive?.content)
        assertEquals(iconProp, RefinelJson.decodeFromString<ResolvedPropValue>(iconEncoded))

        val bindProp: ResolvedPropValue = ResolvedPropValue.StateBind(stateName = "input-text", value = "hello")
        val bindEncoded = RefinelJson.encodeToString(bindProp)
        val bindObj = RefinelJson.parseToJsonElement(bindEncoded).jsonObject
        assertEquals("state_bind", bindObj["type"]?.jsonPrimitive?.content)
        assertEquals("input-text", bindObj["state_name"]?.jsonPrimitive?.content)
        assertEquals("hello", bindObj["value"]?.jsonPrimitive?.content)
        assertEquals(bindProp, RefinelJson.decodeFromString<ResolvedPropValue>(bindEncoded))

        val percentProp: ResolvedPropValue = ResolvedPropValue.Percent(50.5)
        val percentEncoded = RefinelJson.encodeToString(percentProp)
        val percentObj = RefinelJson.parseToJsonElement(percentEncoded).jsonObject
        assertEquals("percent", percentObj["type"]?.jsonPrimitive?.content)
        assertEquals(50.5, percentObj["value"]?.jsonPrimitive?.doubleOrNull)
        assertEquals(percentProp, RefinelJson.decodeFromString<ResolvedPropValue>(percentEncoded))

        val percentLiteral: LiteralValue = LiteralValue.Percent(33.5)
        val percentLiteralEncoded = RefinelJson.encodeToString(percentLiteral)
        val percentLiteralObj = RefinelJson.parseToJsonElement(percentLiteralEncoded).jsonObject
        assertEquals("percent", percentLiteralObj["type"]?.jsonPrimitive?.content)
        assertEquals(33.5, percentLiteralObj["value"]?.jsonPrimitive?.doubleOrNull)
        assertEquals(percentLiteral, RefinelJson.decodeFromString<LiteralValue>(percentLiteralEncoded))

        // Verify all 15 abstract icon names are recognized
        assertEquals(15, RefinelIcons.knownNames.size)
        assertEquals("copy", RefinelIcons.normalize(":icon/copy"))
    }

    @Test
    fun tokensSnapshotUsageCountsDecodingAndFallback() {
        val withUsageJson = """
            {
                "colors": [{ "name": "primary", "light": "#2563EB", "dark": "#60A5FA" }],
                "spaces": [{ "name": "md", "value": 16 }],
                "radii": [{ "name": "md", "value": 12 }],
                "usage_counts": { ":color/primary": 3, ":space/md": 2 }
            }
        """.trimIndent()
        val decoded = RefinelJson.decodeFromString<TokensSnapshot>(withUsageJson)
        assertEquals(3, decoded.usageCount(":color/primary", "color", "primary"))
        assertEquals(2, decoded.usageCount(":space/md", "space", "md"))

        val legacyJson = """{"colors":[],"spaces":[],"radii":[]}"""
        val legacy = RefinelJson.decodeFromString<TokensSnapshot>(legacyJson)
        assertTrue(legacy.usageCounts.isEmpty())
    }

    @Test
    fun rewriteOpsUseOpDiscriminatorIncludingV7LayoutAndIconOps() {
        val ops = listOf<RewriteOp>(
            RewriteOp.SetNodePropLiteral("title", "size", LiteralValue.IntVal(34)),
            RewriteOp.SetNodePropToken("copy_btn", "bg", ":color/primary"),
            RewriteOp.SetNodePropIcon("copy_btn", "icon", ":icon/copy"),
            RewriteOp.RemoveNodeProp("title", "font"),
            RewriteOp.UpdateColorToken("primary", light = "#EF4444", dark = null),
            RewriteOp.UpdateNumberToken(TokenCategory.Space, "md", 20.0),
            RewriteOp.ToggleStackAxis("controls_row"),
            RewriteOp.MoveNode("copy_btn", "home", 1),
            RewriteOp.ReplaceScreen("Home", "(screen Home ...)"),
        )
        for (op in ops) {
            val encoded = RefinelJson.encodeToString(op)
            val decoded = RefinelJson.decodeFromString<RewriteOp>(encoded)
            assertEquals(op, decoded)
        }

        val iconObj = RefinelJson.parseToJsonElement(RefinelJson.encodeToString(ops[2])).jsonObject
        assertEquals("set_node_prop_icon", iconObj["op"]?.jsonPrimitive?.content)
        assertEquals(":icon/copy", iconObj["icon_ref"]?.jsonPrimitive?.content)

        val toggleObj = RefinelJson.parseToJsonElement(RefinelJson.encodeToString(ops[6])).jsonObject
        assertEquals("toggle_stack_axis", toggleObj["op"]?.jsonPrimitive?.content)
        assertEquals("controls_row", toggleObj["node_id"]?.jsonPrimitive?.content)

        val moveObj = RefinelJson.parseToJsonElement(RefinelJson.encodeToString(ops[7])).jsonObject
        assertEquals("move_node", moveObj["op"]?.jsonPrimitive?.content)
        assertEquals("copy_btn", moveObj["node_id"]?.jsonPrimitive?.content)
        assertEquals("home", moveObj["target_parent_id"]?.jsonPrimitive?.content)
        assertEquals(1, moveObj["index"]?.jsonPrimitive?.int)
    }

    @Test
    fun v7ServerAndClientMessagesFlattenPreviewPatchAndMatchRustWireFormat() {
        val overlay = RefinelPreviewOverlay(
            nodeOverrides = mapOf(
                "title" to mapOf(
                    "size" to ResolvedPropValue.Number(36.0),
                    "icon" to ResolvedPropValue.Icon("sparkles"),
                )
            ),
            colorTokenOverrides = mapOf(
                "primary" to RefinelColorPair(light = "#10B981", dark = "#34D399")
            ),
            numberTokenOverrides = mapOf("space/md" to 24.0),
        )

        val clientPatch: ClientMessage = ClientMessage.PreviewPatch.fromOverlay(overlay)
        val clientPatchJson = RefinelJson.encodeToString(clientPatch)
        val clientPatchObj = RefinelJson.parseToJsonElement(clientPatchJson).jsonObject
        assertEquals("preview_patch", clientPatchObj["type"]?.jsonPrimitive?.content)
        assertNotNull(clientPatchObj["node_overrides"])
        assertNotNull(clientPatchObj["color_token_overrides"])
        assertNotNull(clientPatchObj["number_token_overrides"])
        assertNull(clientPatchObj["overlay"])
        assertEquals(clientPatch, RefinelJson.decodeFromString<ClientMessage>(clientPatchJson))

        val dragLock: ClientMessage = ClientMessage.SetDragLock(active = true)
        val dragLockObj = RefinelJson.parseToJsonElement(RefinelJson.encodeToString(dragLock)).jsonObject
        assertEquals("set_drag_lock", dragLockObj["type"]?.jsonPrimitive?.content)
        assertTrue(dragLockObj["active"]?.jsonPrimitive?.boolean == true)

        val selection = RefinelSelectionState(
            nodeId = "copy_btn",
            nodeKind = "button",
            screen = "Home",
            property = "bg",
            aiRequest = null,
            props = listOf(
                ResolvedProp(
                    name = "icon",
                    value = ResolvedPropValue.Icon("copy"),
                    provenance = PropProvenance.Literal(":icon/copy"),
                )
            ),
        )
        val serverMessages: List<ServerMessage> = listOf(
            ServerMessage.Snapshot(sampleSnapshot(count = 2), "(app CounterApp ...)", canUndo = true, canRedo = false),
            ServerMessage.Diff(RenderDiff(revision = 2), canUndo = true, canRedo = true),
            ServerMessage.Variants(
                active = true,
                variants = listOf(
                    VariantSnapshot("v1", "案A", sampleSnapshot(2), listOf("count"), emptyList())
                ),
                canUndo = true,
                canRedo = false,
            ),
            ServerMessage.PreviewPatch.fromOverlay(overlay),
            ServerMessage.ClearPreview,
            ServerMessage.SelectionSync(selection),
            ServerMessage.SelectionSync(null),
            ServerMessage.DragLockState(active = true),
            ServerMessage.CapabilityRequest("req-1", "clipboard/copy", listOf(RuntimeValue.StringVal("2"))),
            ServerMessage.EditAck(ok = true, revision = 3, error = null),
            ServerMessage.Error("invalid frame"),
        )
        for (msg in serverMessages) {
            val encoded = RefinelJson.encodeToString(msg)
            val decoded = RefinelJson.decodeFromString<ServerMessage>(encoded)
            assertEquals(msg, decoded)
        }

        val clientMessages: List<ClientMessage> = listOf(
            ClientMessage.InvokeAction("increment"),
            ClientMessage.InvokeEvent("tap", "press_btn"),
            ClientMessage.SetState("input-text", RuntimeValue.StringVal("hello")),
            ClientMessage.SelectNode("copy_btn", "bg", null),
            ClientMessage.CommitEdit(listOf(RewriteOp.ToggleStackAxis("home"))),
            ClientMessage.PreviewPatch.fromOverlay(overlay),
            ClientMessage.ClearPreview,
            ClientMessage.SetDragLock(true),
            ClientMessage.Undo,
            ClientMessage.Redo,
            ClientMessage.InvokeVariantAction("v1", "increment"),
            ClientMessage.SetVariantState("v1", "input-text", RuntimeValue.StringVal("draft")),
            ClientMessage.AdoptVariant("v1"),
            ClientMessage.DismissVariants,
            ClientMessage.CapabilityResult("req-1", ok = true, value = RuntimeValue.UnitVal),
            ClientMessage.SetMockMode(true),
        )
        for (msg in clientMessages) {
            val encoded = RefinelJson.encodeToString(msg)
            val decoded = RefinelJson.decodeFromString<ClientMessage>(encoded)
            assertEquals(msg, decoded)
        }

        val invokeEventObj: JsonObject = RefinelJson.parseToJsonElement(
            RefinelJson.encodeToString<ClientMessage>(ClientMessage.InvokeEvent("tap", "press_btn"))
        ).jsonObject
        assertEquals("invoke_event", invokeEventObj["type"]?.jsonPrimitive?.content)
        assertEquals("tap", invokeEventObj["event"]?.jsonPrimitive?.content)
        assertEquals("press_btn", invokeEventObj["source_id"]?.jsonPrimitive?.content)

        val commitObj: JsonObject = RefinelJson.parseToJsonElement(
            RefinelJson.encodeToString<ClientMessage>(ClientMessage.CommitEdit(listOf(RewriteOp.ToggleStackAxis("home"))))
        ).jsonObject
        assertEquals("commit_edit", commitObj["type"]?.jsonPrimitive?.content)
        val firstOp = commitObj["ops"]?.jsonArray?.first()?.jsonObject
        assertEquals("toggle_stack_axis", firstOp?.get("op")?.jsonPrimitive?.content)
    }

    @Test
    fun client60fpsRemotePreviewPatchIgnoresNonRuntimeMessagesAndExecutesCapabilities() = runTest {
        val mockClipboard = MockClipboardCapability()
        val sent = mutableListOf<ClientMessage>()
        val client = RefinelDevClient(
            capabilityExecutor = mockClipboard,
            scope = CoroutineScope(SupervisorJob() + Dispatchers.Unconfined),
            outgoingMessageHandler = { sent.add(it) },
        )

        val snap = sampleSnapshot(count = 7)
        client.handleServerMessage(ServerMessage.Snapshot(snap, "(app ...)", canUndo = true, canRedo = false))
        assertTrue(client.state.value.connectionState.isConnected)
        assertEquals(RuntimeValue.IntVal(7), client.state.value.snapshot?.state?.get("count"))

        // 1. Incoming PreviewPatch applies at 60fps WITHOUT losing runtime state
        val remoteOverlay = RefinelPreviewOverlay(
            nodeOverrides = mapOf("title" to mapOf("size" to ResolvedPropValue.Number(44.0))),
            colorTokenOverrides = mapOf("primary" to RefinelColorPair("#7C3AED", "#A78BFA")),
            numberTokenOverrides = mapOf("space/md" to 30.0),
        )
        client.handleServerMessage(ServerMessage.PreviewPatch.fromOverlay(remoteOverlay))

        val uiAfterRemote = client.state.value
        val title = uiAfterRemote.snapshot!!.tree.findNode("title")!!
        val copyBtn = uiAfterRemote.snapshot!!.tree.findNode("copy_btn")!!
        val home = uiAfterRemote.snapshot!!.tree.findNode("home")!!
        assertEquals(ResolvedPropValue.Number(44.0), uiAfterRemote.effectiveProps(title)["size"])
        assertEquals(ResolvedPropValue.Color("#7C3AED", "#A78BFA"), uiAfterRemote.effectiveProps(copyBtn)["bg"])
        assertEquals(ResolvedPropValue.Number(30.0), uiAfterRemote.effectiveProps(home)["gap"])
        assertEquals(RuntimeValue.IntVal(7), uiAfterRemote.snapshot?.state?.get("count"))

        // 2. Non-runtime v7 ServerMessages are safely ignored without emitting messages or dropping state
        client.handleServerMessage(
            ServerMessage.SelectionSync(
                RefinelSelectionState(nodeId = "copy_btn", nodeKind = "button", screen = "Home", property = "bg")
            )
        )
        client.handleServerMessage(ServerMessage.DragLockState(active = true))
        client.handleServerMessage(
            ServerMessage.Variants(
                active = true,
                variants = listOf(
                    VariantSnapshot("v1", "案A", sampleSnapshot(2), listOf("count"), emptyList())
                ),
            )
        )
        client.handleServerMessage(ServerMessage.EditAck(ok = true, revision = 2, error = null))
        assertTrue(sent.isEmpty())
        assertEquals(ResolvedPropValue.Number(44.0), client.state.value.effectiveProps(title)["size"])
        assertEquals(RuntimeValue.IntVal(7), client.state.value.snapshot?.state?.get("count"))

        // Error records lastError without losing snapshot
        client.handleServerMessage(ServerMessage.Error("server warning"))
        assertEquals("server warning", client.state.value.lastError)
        assertEquals(RuntimeValue.IntVal(7), client.state.value.snapshot?.state?.get("count"))

        // ClearPreview clears remote overrides while preserving live count
        client.handleServerMessage(ServerMessage.ClearPreview)
        assertTrue(client.state.value.remotePreviewOverrides.isEmpty)
        assertEquals(ResolvedPropValue.Color("#2563EB", "#60A5FA"), client.state.value.effectiveProps(copyBtn)["bg"])
        assertEquals(RuntimeValue.IntVal(7), client.state.value.snapshot?.state?.get("count"))

        // 3. Runtime actions and state updates
        client.invokeAction("increment")
        client.setState("memo", RuntimeValue.StringVal("hello"))
        assertTrue(sent.contains(ClientMessage.InvokeAction("increment")))
        assertTrue(sent.contains(ClientMessage.SetState("memo", RuntimeValue.StringVal("hello"))))

        // 4. MockClipboardCapability roundtrip
        client.handleServerMessage(
            ServerMessage.CapabilityRequest("cap-1", "clipboard/copy", listOf(RuntimeValue.StringVal("7")))
        )
        assertEquals(listOf("7"), mockClipboard.copiedTexts)
        assertTrue(
            sent.contains(
                ClientMessage.CapabilityResult(
                    requestId = "cap-1",
                    ok = true,
                    value = RuntimeValue.UnitVal,
                    error = null,
                )
            )
        )

        // 5. State-only Diff preserves remote PreviewPatch; node-patch Diff clears remote PreviewPatch
        client.handleServerMessage(ServerMessage.PreviewPatch.fromOverlay(remoteOverlay))
        client.handleServerMessage(
            ServerMessage.Diff(
                RenderDiff(
                    revision = 2,
                    stateChanges = mapOf("count" to RuntimeValue.IntVal(8)),
                )
            )
        )
        assertFalse(client.state.value.remotePreviewOverrides.isEmpty)
        assertEquals(RuntimeValue.IntVal(8), client.state.value.snapshot?.state?.get("count"))

        client.handleServerMessage(
            ServerMessage.Diff(
                RenderDiff(
                    revision = 3,
                    nodePatches = listOf(
                        NodePatch(
                            id = "title",
                            props = listOf(
                                ResolvedProp("size", ResolvedPropValue.Number(40.0), PropProvenance.Literal("40"))
                            ),
                        )
                    ),
                )
            )
        )
        assertTrue(client.state.value.remotePreviewOverrides.isEmpty)
        assertEquals(RuntimeValue.IntVal(8), client.state.value.snapshot?.state?.get("count"))
        val updatedTitle = client.state.value.snapshot!!.tree.findNode("title")!!
        assertEquals(ResolvedPropValue.Number(40.0), client.state.value.effectiveProps(updatedTitle)["size"])
    }

    @Test
    fun hexAndHsvColorRoundtrip() {
        val parsed = RefinelRgba.parseHex("#2563EB")
        assertNotNull(parsed)
        assertEquals("#2563EB", parsed!!.toHexString())

        val withAlpha = RefinelRgba.parseHex("#EF444480")
        assertNotNull(withAlpha)
        assertEquals("#EF444480", withAlpha!!.toHexString())

        val hsv = parsed.toHsv()
        val rebuilt = RefinelRgba.fromHsv(hsv[0], hsv[1], hsv[2], parsed.alpha)
        assertEquals("#2563EB", rebuilt.toHexString())
    }

    @Test
    fun forRenderTreeSourceIdEditableNodeIdAndActionArgs() = runTest {
        // 1. ResolvedPropValue.Action with 0 args omits "args" key and defaults to emptyList()
        val zeroArgAction: ResolvedPropValue = ResolvedPropValue.Action(name = "increment")
        val zeroArgEncoded = RefinelJson.encodeToString(zeroArgAction)
        val zeroArgObj = RefinelJson.parseToJsonElement(zeroArgEncoded).jsonObject
        assertEquals("action", zeroArgObj["type"]?.jsonPrimitive?.content)
        assertEquals("increment", zeroArgObj["name"]?.jsonPrimitive?.content)
        assertFalse("args" in zeroArgObj)
        assertEquals(
            ResolvedPropValue.Action(name = "increment", args = emptyList()),
            RefinelJson.decodeFromString<ResolvedPropValue>("""{"type":"action","name":"increment"}"""),
        )

        // 2. ResolvedPropValue.Action with args matches Rust wire format and roundtrips cleanly
        val toggleAction: ResolvedPropValue = ResolvedPropValue.Action(
            name = "toggle-task",
            args = listOf(
                RuntimeValue.IntVal(42),
                RuntimeValue.EnumVal(enumName = "Filter", variant = "Active", payload = null),
            ),
        )
        val toggleEncoded = RefinelJson.encodeToString(toggleAction)
        val toggleObj = RefinelJson.parseToJsonElement(toggleEncoded).jsonObject
        assertEquals("action", toggleObj["type"]?.jsonPrimitive?.content)
        assertEquals("toggle-task", toggleObj["name"]?.jsonPrimitive?.content)
        val encodedArgs = toggleObj["args"]!!.jsonArray
        assertEquals(2, encodedArgs.size)
        assertEquals("int", encodedArgs[0].jsonObject["type"]?.jsonPrimitive?.content)
        assertEquals(42L, encodedArgs[0].jsonObject["value"]?.jsonPrimitive?.long)
        assertEquals("enum", encodedArgs[1].jsonObject["type"]?.jsonPrimitive?.content)
        assertEquals(toggleAction, RefinelJson.decodeFromString<ResolvedPropValue>(toggleEncoded))

        // 3. RenderNode.source_id omitted when null, encoded when present, preserved across patches
        val plainNode = RenderNode(id = "header", kind = "text")
        assertNull(plainNode.sourceId)
        assertEquals("header", plainNode.editableNodeId)
        val plainObj = RefinelJson.parseToJsonElement(RefinelJson.encodeToString(plainNode)).jsonObject
        assertFalse("source_id" in plainObj)

        // 4. Full "for" render tree decoded verbatim from Rust wire format
        val forTreeJson = """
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
                                                "provenance": { "kind": "literal", "source": "\"Toggle\"" }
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
        """.trimIndent()

        val tree = RefinelJson.decodeFromString<RenderNode>(forTreeJson)
        val roundtripped = RefinelJson.decodeFromString<RenderNode>(RefinelJson.encodeToString(tree))
        assertEquals(tree, roundtripped)

        val forNode = tree.findNode("task_list")
        assertNotNull(forNode)
        assertEquals("for", forNode!!.kind)
        assertNull(forNode.sourceId)
        assertEquals(2, forNode.children.size)

        val row1 = tree.findNode("task_row#1")!!
        val row2 = tree.findNode("task_row#2")!!
        assertEquals("task_row", row1.sourceId)
        assertEquals("task_row", row1.editableNodeId)
        assertEquals("task_row", row2.sourceId)
        assertEquals("task_row", row2.editableNodeId)

        val row1Obj = RefinelJson.parseToJsonElement(RefinelJson.encodeToString(row1)).jsonObject
        assertEquals("task_row", row1Obj["source_id"]?.jsonPrimitive?.content)

        val toggleBtn = tree.findNode("toggle_btn#1")!!
        assertEquals("toggle_btn", toggleBtn.sourceId)
        assertEquals("toggle_btn", toggleBtn.editableNodeId)
        assertEquals(
            ResolvedPropValue.Action(name = "toggle-task", args = listOf(RuntimeValue.IntVal(1))),
            toggleBtn.prop("on-tap")?.value,
        )

        // Patching preserves sourceId
        val patchedTree = tree.applyingPatches(
            mapOf(
                "task_row#1" to NodePatch(
                    id = "task_row#1",
                    props = listOf(
                        ResolvedProp("gap", ResolvedPropValue.Number(20.0), PropProvenance.Literal("20")),
                    ),
                )
            )
        )
        assertEquals("task_row", patchedTree.findNode("task_row#1")?.sourceId)
        assertEquals(ResolvedPropValue.Number(20.0), patchedTree.findNode("task_row#1")?.prop("gap")?.value)

        // Remote PreviewPatch targeting template sourceId applies to all rendered loop instances
        val mockClipboard = MockClipboardCapability()
        val sent = mutableListOf<ClientMessage>()
        val client = RefinelDevClient(
            capabilityExecutor = mockClipboard,
            scope = CoroutineScope(SupervisorJob() + Dispatchers.Unconfined),
            outgoingMessageHandler = { sent.add(it) },
        )
        val snapshot = RuntimeSnapshot(
            appName = "TasksApp",
            screen = "Home",
            tokens = TokensSnapshot(),
            capabilities = emptyList(),
            state = emptyMap(),
            tree = tree,
            revision = 1,
        )
        client.handleServerMessage(ServerMessage.Snapshot(snapshot, "(app TasksApp ...)"))

        val templatePreview = RefinelPreviewOverlay(
            nodeOverrides = mapOf(
                row1.editableNodeId to mapOf("gap" to ResolvedPropValue.Number(24.0))
            )
        )
        client.handleServerMessage(ServerMessage.PreviewPatch.fromOverlay(templatePreview))
        assertEquals(ResolvedPropValue.Number(24.0), client.state.value.effectiveProps(row1)["gap"])
        assertEquals(ResolvedPropValue.Number(24.0), client.state.value.effectiveProps(row2)["gap"])

        val btnAction = toggleBtn.prop("on-tap")?.value as ResolvedPropValue.Action
        client.invokeAction(btnAction.name, btnAction.args)
        assertTrue(
            sent.contains(
                ClientMessage.InvokeAction(
                    action = "toggle-task",
                    args = listOf(RuntimeValue.IntVal(1)),
                )
            )
        )
    }

    @Test
    fun diffAnimationsAdvanceReplayTokensAndResetOnSnapshot() = runTest {
        val legacyDiff = RefinelJson.decodeFromString<RenderDiff>(
            """{"revision":1,"state_changes":{},"tokens_changed":false,"tokens":null,"node_patches":[],"full_tree":null}"""
        )
        assertTrue(legacyDiff.animations.isEmpty())

        val sent = mutableListOf<ClientMessage>()
        val client = RefinelDevClient(
            scope = CoroutineScope(SupervisorJob() + Dispatchers.Unconfined),
            outgoingMessageHandler = { sent.add(it) },
        )
        val snap = sampleSnapshot(count = 1)
        client.handleServerMessage(ServerMessage.Snapshot(snap, "(app ...)"))
        client.handleServerMessage(
            ServerMessage.Diff(RenderDiff(revision = 2, animations = listOf("card", "card", "row_btn")))
        )
        assertEquals(2, client.state.value.animationReplayTokens["card"])
        assertEquals(1, client.state.value.animationReplayTokens["row_btn"])
        assertEquals(
            2,
            client.state.value.animationReplayToken(RenderNode(id = "card", kind = "box")),
        )
        assertEquals(
            1,
            client.state.value.animationReplayToken(
                RenderNode(id = "row_btn#1", kind = "button", sourceId = "row_btn")
            ),
        )

        client.handleServerMessage(ServerMessage.Snapshot(snap, "(app ...)"))
        assertTrue(client.state.value.animationReplayTokens.isEmpty())
    }

    private fun sampleSnapshot(count: Long): RuntimeSnapshot {
        val tokens = TokensSnapshot(
            colors = listOf(
                ColorTokenSnapshot("bg", "#F8FAFC", "#0F172A"),
                ColorTokenSnapshot("primary", "#2563EB", "#60A5FA"),
            ),
            spaces = listOf(
                NumberTokenSnapshot("sm", 8.0),
                NumberTokenSnapshot("md", 16.0),
            ),
            radii = listOf(
                NumberTokenSnapshot("md", 12.0),
            ),
            usageCounts = mapOf(":color/primary" to 2, ":space/md" to 1),
        )
        val tree = RenderNode(
            id = "home",
            kind = "vstack",
            props = listOf(
                ResolvedProp("gap", ResolvedPropValue.Number(16.0), PropProvenance.Token(":space/md", "space", "md")),
                ResolvedProp("bg", ResolvedPropValue.Color("#F8FAFC", "#0F172A"), PropProvenance.Token(":color/bg", "color", "bg")),
            ),
            children = listOf(
                RenderNode(
                    id = "title",
                    kind = "text",
                    props = listOf(
                        ResolvedProp("value", ResolvedPropValue.Str("Count: $count"), PropProvenance.Expression("(str \"Count: \" count)")),
                        ResolvedProp("size", ResolvedPropValue.Number(28.0), PropProvenance.Literal("28")),
                    ),
                ),
                RenderNode(
                    id = "copy_btn",
                    kind = "button",
                    props = listOf(
                        ResolvedProp("label", ResolvedPropValue.Str("Copy"), PropProvenance.Literal("\"Copy\"")),
                        ResolvedProp("icon", ResolvedPropValue.Icon("copy"), PropProvenance.Literal(":icon/copy")),
                        ResolvedProp("bg", ResolvedPropValue.Color("#2563EB", "#60A5FA"), PropProvenance.Token(":color/primary", "color", "primary")),
                        ResolvedProp("on-tap", ResolvedPropValue.Action("copy-count"), PropProvenance.Literal("(call copy-count)")),
                    ),
                ),
            ),
        )
        return RuntimeSnapshot(
            appName = "CounterApp",
            screen = "Home",
            tokens = tokens,
            capabilities = listOf("clipboard/copy"),
            state = mapOf("count" to RuntimeValue.IntVal(count), "copied" to RuntimeValue.BoolVal(false)),
            tree = tree,
            revision = 1,
        )
    }
    @Test
    fun invokeEventAndDeclarativeTriggerLookupRespectPreviewOverrides() = runTest {
        val sent = mutableListOf<ClientMessage>()
        val client = RefinelDevClient(
            scope = CoroutineScope(SupervisorJob() + Dispatchers.Unconfined),
            outgoingMessageHandler = { sent.add(it) },
        )
        val tree = RenderNode(
            id = "home",
            kind = "vstack",
            children = listOf(
                RenderNode(
                    id = "card",
                    kind = "box",
                    props = listOf(
                        ResolvedProp(
                            name = "animate-on",
                            value = ResolvedPropValue.Keyword("tap/press_btn"),
                            provenance = PropProvenance.Literal(":tap/press_btn"),
                        )
                    ),
                )
            ),
        )
        val snapshot = RuntimeSnapshot(
            appName = "TriggerApp",
            screen = "Home",
            tokens = TokensSnapshot(),
            capabilities = emptyList(),
            state = emptyMap(),
            tree = tree,
            revision = 1,
        )
        client.handleServerMessage(ServerMessage.Snapshot(snapshot, "(app TriggerApp ...)"))
        assertTrue(client.state.value.hasAnimationTrigger("tap", "press_btn"))
        assertFalse(client.state.value.hasAnimationTrigger("submit", "press_btn"))
        client.invokeEvent("tap", "press_btn")
        assertEquals(ClientMessage.InvokeEvent("tap", "press_btn"), sent.last())
    }

    @Test
    fun phase2RadialGradientDerivedSnapshotAndIfTransitionWireDecoding() {
        // 1. Verbatim Rust serde JSON for `radial_gradient`
        val rustRadialJson = """
            {
                "type": "radial_gradient",
                "stops": [
                    { "light": "#FFFFFF", "dark": "#1E293B", "position": 0.0 },
                    { "light": "#2563EB", "dark": "#60A5FA", "position": 1.0 }
                ]
            }
        """.trimIndent()
        val decodedRadial = RefinelJson.decodeFromString<ResolvedPropValue>(rustRadialJson)
        val expectedRadial = ResolvedPropValue.RadialGradient(
            stops = listOf(
                ResolvedPropValue.GradientStop(light = "#FFFFFF", dark = "#1E293B", position = 0.0),
                ResolvedPropValue.GradientStop(light = "#2563EB", dark = "#60A5FA", position = 1.0),
            ),
        )
        assertEquals(expectedRadial, decodedRadial)
        val reencodedRadial = RefinelJson.encodeToString<ResolvedPropValue>(expectedRadial)
        val radialObj = RefinelJson.parseToJsonElement(reencodedRadial).jsonObject
        assertEquals("radial_gradient", radialObj["type"]?.jsonPrimitive?.content)
        assertEquals(2, radialObj["stops"]?.jsonArray?.size)
        assertEquals(expectedRadial, RefinelJson.decodeFromString<ResolvedPropValue>(reencodedRadial))

        // 2. RuntimeSnapshot with `derived` map and `if` node `:transition`/`:duration` props
        val snapshotJson = """
            {
                "app_name": "Phase2App",
                "screen": "Home",
                "screens": ["Home"],
                "can_go_back": false,
                "tokens": { "colors": [], "spaces": [], "radii": [] },
                "capabilities": ["device/uuid", "clock/now-ms"],
                "state": { "count": { "type": "int", "value": 3 } },
                "derived": {
                    "doubled": { "type": "int", "value": 6 },
                    "label": { "type": "string", "value": "Total: 6" }
                },
                "tree": {
                    "id": "root",
                    "kind": "vstack",
                    "props": [],
                    "children": [
                        {
                            "id": "banner_if",
                            "kind": "if",
                            "active_branch": true,
                            "props": [
                                {
                                    "name": "transition",
                                    "value": { "type": "keyword", "value": ":slide-down" },
                                    "provenance": { "kind": "literal", "source": ":slide-down" }
                                },
                                {
                                    "name": "duration",
                                    "value": { "type": "number", "value": 250 },
                                    "provenance": { "kind": "literal", "source": "250" }
                                }
                            ],
                            "children": [
                                { "id": "banner", "kind": "text", "props": [], "children": [] }
                            ]
                        }
                    ]
                },
                "revision": 5
            }
        """.trimIndent()
        val snap = RefinelJson.decodeFromString<RuntimeSnapshot>(snapshotJson)
        assertEquals(RuntimeValue.IntVal(6), snap.derived["doubled"])
        assertEquals(RuntimeValue.StringVal("Total: 6"), snap.derived["label"])
        val ifNode = snap.tree.findNode("banner_if")
        assertNotNull(ifNode)
        assertEquals(true, ifNode!!.activeBranch)
        assertEquals(ResolvedPropValue.Keyword(":slide-down"), ifNode.prop("transition")?.value)
        assertEquals(ResolvedPropValue.Number(250.0), ifNode.prop("duration")?.value)

        // 3. Legacy RuntimeSnapshot without `derived` still decodes cleanly
        val legacySnapJson = """
            {
                "app_name": "LegacyApp",
                "screen": "Home",
                "tokens": { "colors": [], "spaces": [], "radii": [] },
                "capabilities": [],
                "state": {},
                "tree": { "id": "root", "kind": "vstack", "props": [], "children": [] },
                "revision": 1
            }
        """.trimIndent()
        val legacySnap = RefinelJson.decodeFromString<RuntimeSnapshot>(legacySnapJson)
        assertTrue(legacySnap.derived.isEmpty())
    }

    @Test
    fun resolvedIconDeserializesShapesAndLegacyFormatBackwardCompatibly() {
        val withShapesJson = """
            {"type":"icon","name":"star","shapes":[{"d":"M 12 2 L 15 9 Z","filled":true},{"d":"M 0 0 L 24 24","filled":false}]}
        """.trimIndent()
        val withShapes = RefinelJson.decodeFromString<ResolvedPropValue>(withShapesJson)
        assertTrue(withShapes is ResolvedPropValue.Icon)
        val iconWithShapes = withShapes as ResolvedPropValue.Icon
        assertEquals("star", iconWithShapes.name)
        assertEquals(2, iconWithShapes.shapes.size)
        assertEquals("M 12 2 L 15 9 Z", iconWithShapes.shapes[0].d)
        assertTrue(iconWithShapes.shapes[0].filled)
        assertEquals("M 0 0 L 24 24", iconWithShapes.shapes[1].d)
        assertFalse(iconWithShapes.shapes[1].filled)

        // Legacy payload omitting `shapes` must decode with emptyList()
        val legacyJson = """{"type":"icon","name":"heart"}"""
        val legacy = RefinelJson.decodeFromString<ResolvedPropValue>(legacyJson) as ResolvedPropValue.Icon
        assertEquals("heart", legacy.name)
        assertTrue(legacy.shapes.isEmpty())

        // Encoding legacy icon omits empty shapes
        val encodedLegacy = RefinelJson.encodeToString<ResolvedPropValue>(legacy)
        assertFalse(encodedLegacy.contains("shapes"))
    }

}
