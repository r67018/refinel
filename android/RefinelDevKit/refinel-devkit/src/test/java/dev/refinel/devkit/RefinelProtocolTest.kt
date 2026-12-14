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
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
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

        val commitObj: JsonObject = RefinelJson.parseToJsonElement(
            RefinelJson.encodeToString<ClientMessage>(ClientMessage.CommitEdit(listOf(RewriteOp.ToggleStackAxis("home"))))
        ).jsonObject
        assertEquals("commit_edit", commitObj["type"]?.jsonPrimitive?.content)
        val firstOp = commitObj["ops"]?.jsonArray?.first()?.jsonObject
        assertEquals("toggle_stack_axis", firstOp?.get("op")?.jsonPrimitive?.content)
    }

    @Test
    fun client60fpsPreviewPatchMergingSelectionSyncDragLockAndMockClipboard() = runTest {
        val mockClipboard = MockClipboardCapability()
        val sent = mutableListOf<ClientMessage>()
        val client = RefinelDevClient(
            realCapabilityExecutor = mockClipboard,
            mockClipboard = mockClipboard,
            scope = CoroutineScope(SupervisorJob() + Dispatchers.Unconfined),
            outgoingMessageHandler = { sent.add(it) },
        )

        val snap = sampleSnapshot(count = 7)
        client.handleServerMessage(ServerMessage.Snapshot(snap, "(app ...)", canUndo = true, canRedo = false))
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

        // Local override wins over remote override
        client.setLiveNodePropOverride("title", "size", ResolvedPropValue.Number(52.0))
        assertEquals(ResolvedPropValue.Number(52.0), client.state.value.effectiveProps(title)["size"])

        // ClearPreview clears remote overrides while preserving live count
        client.handleServerMessage(ServerMessage.ClearPreview)
        assertTrue(client.state.value.remotePreviewOverrides.isEmpty)
        assertEquals(ResolvedPropValue.Color("#2563EB", "#60A5FA"), client.state.value.effectiveProps(copyBtn)["bg"])
        assertEquals(RuntimeValue.IntVal(7), client.state.value.snapshot?.state?.get("count"))

        // 2. SelectionSync updates selection without echoing SelectNode back
        client.handleServerMessage(
            ServerMessage.SelectionSync(
                RefinelSelectionState(nodeId = "copy_btn", nodeKind = "button", screen = "Home", property = "bg")
            )
        )
        assertEquals("copy_btn", client.state.value.selectedNodeId)
        assertEquals("bg", client.state.value.selectedProperty)
        assertTrue(sent.isEmpty())

        // 3. DragLock + live preview broadcast + ToggleStackAxis / MoveNode
        client.handleServerMessage(ServerMessage.DragLockState(active = true))
        assertTrue(client.state.value.isRemoteDragLocked)
        assertTrue(client.state.value.isDragLocked)
        client.handleServerMessage(ServerMessage.DragLockState(active = false))
        assertFalse(client.state.value.isRemoteDragLocked)

        client.setDragLock(true)
        client.setDragLock(true) // deduped
        client.setLiveNodePropOverride("title", "size", ResolvedPropValue.Number(40.0), broadcast = true)
        client.setDragLock(false)
        client.toggleStackAxis("home")
        client.moveNode("copy_btn", "home", 0)

        assertEquals(1, sent.count { it == ClientMessage.SetDragLock(true) })
        assertEquals(1, sent.count { it == ClientMessage.SetDragLock(false) })
        assertTrue(sent.any { it is ClientMessage.PreviewPatch && it.nodeOverrides["title"]?.get("size") == ResolvedPropValue.Number(40.0) })
        assertTrue(sent.contains(ClientMessage.CommitEdit(listOf(RewriteOp.ToggleStackAxis("home")))))
        assertTrue(sent.contains(ClientMessage.CommitEdit(listOf(RewriteOp.MoveNode("copy_btn", "home", 0)))))

        // 4. MockClipboardCapability roundtrip
        client.setMockCapabilitiesEnabled(true)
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

        // 5. Diff clears preview overrides while preserving live state
        client.handleServerMessage(
            ServerMessage.Diff(
                RenderDiff(
                    revision = 2,
                    nodePatches = listOf(
                        NodePatch(
                            id = "title",
                            props = listOf(
                                ResolvedProp("size", ResolvedPropValue.Number(40.0), PropProvenance.Literal("40"))
                            ),
                        )
                    ),
                ),
                canUndo = true,
                canRedo = false,
            )
        )
        assertTrue(client.state.value.liveNodeOverrides.isEmpty())
        assertEquals(RuntimeValue.IntVal(7), client.state.value.snapshot?.state?.get("count"))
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
}
