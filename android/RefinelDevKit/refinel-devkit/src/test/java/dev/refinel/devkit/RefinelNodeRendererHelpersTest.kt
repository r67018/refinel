package dev.refinel.devkit

import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.LayoutDirection
import dev.refinel.devkit.animation.RefinelAnimationPreset
import dev.refinel.devkit.animation.RefinelAnimationSpec
import dev.refinel.devkit.capabilities.AndroidClockCapability
import dev.refinel.devkit.capabilities.AndroidDeviceUuidCapability
import dev.refinel.devkit.capabilities.MockClockCapability
import dev.refinel.devkit.capabilities.MockDeviceUuidCapability
import dev.refinel.devkit.capabilities.MockStorageCapability
import dev.refinel.devkit.capabilities.MockUrlOpenCapability
import dev.refinel.devkit.capabilities.isAllowedExternalUrl
import dev.refinel.devkit.protocol.PropProvenance
import dev.refinel.devkit.protocol.RenderNode
import dev.refinel.devkit.protocol.ResolvedProp
import dev.refinel.devkit.protocol.ResolvedPropValue
import dev.refinel.devkit.protocol.RuntimeValue
import dev.refinel.devkit.renderer.RefinelSafeAreaMode
import dev.refinel.devkit.renderer.applyTextTransform
import dev.refinel.devkit.renderer.buildLazyListEntries
import dev.refinel.devkit.renderer.refinelApplyTextTransform
import dev.refinel.devkit.renderer.resolveSafeAreaMode
import dev.refinel.devkit.renderer.resolveTransitionSpec
import dev.refinel.devkit.renderer.clampTabIndex
import dev.refinel.devkit.renderer.collectAlertNodes
import dev.refinel.devkit.renderer.collectDialogNodes
import dev.refinel.devkit.renderer.collectSheetNodes
import dev.refinel.devkit.renderer.computeSliderSteps
import dev.refinel.devkit.renderer.filterNonAlertChildren
import dev.refinel.devkit.renderer.filterNonOverlayChildren
import dev.refinel.devkit.renderer.formatStepperDisplayValue
import dev.refinel.devkit.renderer.formatUtcMillisToIsoDate
import dev.refinel.devkit.renderer.hasRichLabelChildren
import dev.refinel.devkit.renderer.isUtcDateMillisInRange
import dev.refinel.devkit.renderer.normalizeAssetRelativePath
import dev.refinel.devkit.renderer.parseIsoDateToUtcMillis
import dev.refinel.devkit.renderer.refinelTruncateScalars
import dev.refinel.devkit.renderer.resolveActiveTabIndex
import dev.refinel.devkit.renderer.resolveFlexWeight
import dev.refinel.devkit.renderer.resolveImeAction
import dev.refinel.devkit.renderer.resolveKeyboardType
import dev.refinel.devkit.renderer.resolveLayoutDirection
import dev.refinel.devkit.renderer.resolveMaxLength
import dev.refinel.devkit.renderer.resolveOptionItems
import dev.refinel.devkit.renderer.resolveScrollAxis
import dev.refinel.devkit.renderer.resolveSelectedOptionLabel
import dev.refinel.devkit.renderer.resolveTabsPosition
import dev.refinel.devkit.renderer.resolveTransitionKind
import dev.refinel.devkit.renderer.resolvedMarginEdges
import dev.refinel.devkit.renderer.resolvedPaddingEdges
import dev.refinel.devkit.renderer.richLabelChildren
import dev.refinel.devkit.renderer.sanitizeDrawableResourceName
import dev.refinel.devkit.renderer.shouldUseLazyStack
import dev.refinel.devkit.renderer.snapSliderValue
import dev.refinel.devkit.renderer.splitDisclosureParts
import dev.refinel.devkit.renderer.stepClampedValue
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class RefinelNodeRendererHelpersTest {
    @Test
    fun lazyStackActivatesOnlyForSingleAxisNonWrappedNonNestedForStacks() {
        val forChild = RenderNode(
            id = "list-for",
            kind = "for",
            children = listOf(RenderNode(id = "row-1", kind = "text")),
        )
        val staticChild = RenderNode(id = "header", kind = "text")

        assertTrue(
            shouldUseLazyStack(
                stackKind = "vstack",
                scrollAxis = "vertical",
                wraps = false,
                ancestorScrollV = false,
                ancestorScrollH = false,
                children = listOf(staticChild, forChild),
            ),
        )
        // Nested vertical scroll must fall back to eager Column.
        assertFalse(
            shouldUseLazyStack(
                stackKind = "vstack",
                scrollAxis = "vertical",
                wraps = false,
                ancestorScrollV = true,
                ancestorScrollH = false,
                children = listOf(forChild),
            ),
        )
        // Horizontal ancestor scroll does NOT block vertical lazy list.
        assertTrue(
            shouldUseLazyStack(
                stackKind = "vstack",
                scrollAxis = "vertical",
                wraps = false,
                ancestorScrollV = false,
                ancestorScrollH = true,
                children = listOf(forChild),
            ),
        )
        // :scroll :both must stay eager.
        assertFalse(
            shouldUseLazyStack(
                stackKind = "vstack",
                scrollAxis = "both",
                wraps = false,
                ancestorScrollV = false,
                ancestorScrollH = false,
                children = listOf(forChild),
            ),
        )
        // hstack lazy row respects wrap and ancestorScrollH.
        assertTrue(
            shouldUseLazyStack(
                stackKind = "hstack",
                scrollAxis = "horizontal",
                wraps = false,
                ancestorScrollV = false,
                ancestorScrollH = false,
                children = listOf(forChild),
            ),
        )
        assertFalse(
            shouldUseLazyStack(
                stackKind = "hstack",
                scrollAxis = "horizontal",
                wraps = true,
                ancestorScrollV = false,
                ancestorScrollH = false,
                children = listOf(forChild),
            ),
        )
        assertFalse(
            shouldUseLazyStack(
                stackKind = "hstack",
                scrollAxis = "horizontal",
                wraps = false,
                ancestorScrollV = false,
                ancestorScrollH = true,
                children = listOf(forChild),
            ),
        )
        // No direct `for` child -> eager.
        assertFalse(
            shouldUseLazyStack(
                stackKind = "vstack",
                scrollAxis = "vertical",
                wraps = false,
                ancestorScrollV = false,
                ancestorScrollH = false,
                children = listOf(staticChild),
            ),
        )
    }

    @Test
    fun lazyListEntriesUseBundleSafeNamespacedStringKeys() {
        val children = listOf(
            RenderNode(id = "hdr", kind = "text"),
            RenderNode(
                id = "loop1",
                kind = "for",
                children = listOf(
                    RenderNode(id = "item-a", kind = "box"),
                    RenderNode(id = "item-b", kind = "box"),
                ),
            ),
            RenderNode(id = "ftr", kind = "text"),
        )
        val entries = buildLazyListEntries(children)
        assertEquals(
            listOf("s:hdr", "f:loop1:item-a", "f:loop1:item-b", "s:ftr"),
            entries.map { it.key },
        )
    }

    @Test
    fun lazyListEntriesDeduplicateCollidingItemIdsSafely() {
        val children = listOf(
            RenderNode(
                id = "loop1",
                kind = "for",
                children = listOf(
                    RenderNode(id = "dup", kind = "box"),
                    RenderNode(id = "dup", kind = "box"),
                ),
            ),
        )
        val entries = buildLazyListEntries(children)
        assertEquals(2, entries.map { it.key }.distinct().size)
        assertEquals("f:loop1:dup", entries[0].key)
    }

    @Test
    fun resolveScrollAxisHandlesBoolAndKeywords() {
        assertEquals("vertical", resolveScrollAxis(ResolvedPropValue.Bool(true)))
        assertEquals("none", resolveScrollAxis(ResolvedPropValue.Bool(false)))
        assertEquals("horizontal", resolveScrollAxis(ResolvedPropValue.Keyword(":horizontal")))
        assertEquals("both", resolveScrollAxis(ResolvedPropValue.Keyword(":both")))
        assertEquals("none", resolveScrollAxis(null))
    }

    @Test
    fun imagePathAndDrawableSanitizationFollowsContract() {
        assertEquals("assets/hero.png", normalizeAssetRelativePath("./assets/hero.png"))
        assertEquals("assets/hero.png", normalizeAssetRelativePath("/assets/hero.png"))
        assertEquals("hero_banner_2x", sanitizeDrawableResourceName("assets/Hero-Banner@2x.png"))
    }

    @Test
    fun sliderStepCalculationAndSnapping() {
        assertEquals(0, computeSliderSteps(0f, 100f, 0f))
        assertEquals(9, computeSliderSteps(0f, 100f, 10f))
        assertEquals(20f, snapSliderValue(23f, 0f, 100f, 10f), 0.001f)
        assertEquals(30f, snapSliderValue(26f, 0f, 100f, 10f), 0.001f)
        assertEquals(100f, snapSliderValue(150f, 0f, 100f, 10f), 0.001f)
        assertEquals(0f, snapSliderValue(-10f, 0f, 100f, 10f), 0.001f)
    }

    @Test
    fun isoDateRoundTripAndBounds() {
        val minMs = parseIsoDateToUtcMillis("2025-01-01")
        val midMs = parseIsoDateToUtcMillis("2025-06-15")
        val maxMs = parseIsoDateToUtcMillis("2025-12-31")
        assertNotNull(minMs)
        assertNotNull(midMs)
        assertNotNull(maxMs)
        assertNull(parseIsoDateToUtcMillis("not-a-date"))
        assertEquals("2025-06-15", formatUtcMillisToIsoDate(midMs!!))
        assertTrue(isUtcDateMillisInRange(midMs, minMs, maxMs))
        assertTrue(isUtcDateMillisInRange(minMs!!, minMs, maxMs))
        assertTrue(isUtcDateMillisInRange(maxMs!!, minMs, maxMs))
        assertFalse(isUtcDateMillisInRange(minMs - 86_400_000L, minMs, maxMs))
        assertFalse(isUtcDateMillisInRange(maxMs + 86_400_000L, minMs, maxMs))
    }

    @Test
    fun alertsHaveZeroFootprintInContainersAndLazyLists() {
        val alertNode = RenderNode(id = "confirm-delete", kind = "alert")
        val textNode = RenderNode(id = "title", kind = "text")
        val loopNode = RenderNode(
            id = "loop1",
            kind = "for",
            children = listOf(RenderNode(id = "row-1", kind = "text")),
        )
        val root = RenderNode(
            id = "root",
            kind = "vstack",
            children = listOf(textNode, alertNode, loopNode),
        )
        assertEquals(listOf("title", "loop1"), filterNonAlertChildren(root.children).map { it.id })
        assertEquals(listOf("s:title", "f:loop1:row-1"), buildLazyListEntries(root.children).map { it.key })
        assertEquals(listOf("confirm-delete"), collectAlertNodes(root).map { it.id })
    }

    @Test
    fun fourSidedPaddingAndMarginRespectPrecedence() {
        val props = mapOf<String, ResolvedPropValue>(
            "padding" to ResolvedPropValue.Number(8.0),
            "padding-x" to ResolvedPropValue.Number(16.0),
            "padding-left" to ResolvedPropValue.Number(24.0),
            "padding-bottom" to ResolvedPropValue.Number(12.0),
            "margin" to ResolvedPropValue.Number(4.0),
            "margin-y" to ResolvedPropValue.Number(10.0),
            "margin-top" to ResolvedPropValue.Number(20.0),
        )
        val pad = resolvedPaddingEdges(props)
        assertEquals(8.0, pad.top, 0.001)
        assertEquals(16.0, pad.right, 0.001)
        assertEquals(12.0, pad.bottom, 0.001)
        assertEquals(24.0, pad.left, 0.001)

        val margin = resolvedMarginEdges(props)
        assertEquals(20.0, margin.top, 0.001)
        assertEquals(4.0, margin.right, 0.001)
        assertEquals(10.0, margin.bottom, 0.001)
        assertEquals(4.0, margin.left, 0.001)
    }

    @Test
    fun imeActionAndStepperHelpersWork() {
        assertEquals(ImeAction.Done, resolveImeAction(ResolvedPropValue.Keyword(":done"), hasSubmit = false))
        assertEquals(ImeAction.Go, resolveImeAction(ResolvedPropValue.Keyword(":go"), hasSubmit = false))
        assertEquals(ImeAction.Next, resolveImeAction(ResolvedPropValue.Keyword(":next"), hasSubmit = false))
        assertEquals(ImeAction.Search, resolveImeAction(ResolvedPropValue.Keyword(":search"), hasSubmit = false))
        assertEquals(ImeAction.Send, resolveImeAction(ResolvedPropValue.Keyword(":send"), hasSubmit = false))
        assertEquals(ImeAction.Done, resolveImeAction(null, hasSubmit = true))
        assertEquals(ImeAction.Default, resolveImeAction(null, hasSubmit = false))

        assertEquals(10.0, stepClampedValue(9.0, 2.0, 0.0, 10.0), 0.001)
        assertEquals(0.0, stepClampedValue(1.0, -5.0, 0.0, 10.0), 0.001)
        assertEquals("5", formatStepperDisplayValue(5.0, isInt = true))
        assertEquals("2.5", formatStepperDisplayValue(2.5, isInt = false))
    }

    @Test
    fun animationScaleInPresetAndScaleRotateKeyframesWork() {
        val spec = RefinelAnimationSpec.fromRaw(animate = ":scale-in")
        assertNotNull(spec)
        assertEquals(RefinelAnimationPreset.SCALE_IN, spec!!.preset)
        val start = spec.evaluate(0.0)
        assertEquals(0.0, start.opacity, 0.001)
        assertEquals(0.92, start.scale, 0.001)
        val end = spec.evaluate(1000.0)
        assertEquals(1.0, end.opacity, 0.001)
        assertEquals(1.0, end.scale, 0.001)

        val custom = RefinelAnimationSpec.fromRaw(
            animate = ":custom",
            keyframes = "0% opacity=50 scale=0.5 rotate=-45deg; 100% opacity=100 scale=1.5 rotate=45deg",
            durationMs = 100.0,
            easing = ":linear",
        )
        assertNotNull(custom)
        val mid = custom!!.evaluate(50.0)
        assertEquals(0.75, mid.opacity, 0.001)
        assertEquals(1.0, mid.scale, 0.001)
        assertEquals(0.0, mid.rotationDeg, 0.001)
    }

    @Test
    fun storageAndUrlCapabilitiesFollowContract() = runTest {
        val storage = MockStorageCapability()
        assertEquals(RuntimeValue.OptionVal(null), storage.execute("storage/get", listOf(RuntimeValue.StringVal("k"))))
        assertEquals(
            RuntimeValue.UnitVal,
            storage.execute("storage/set", listOf(RuntimeValue.StringVal("k"), RuntimeValue.StringVal("v"))),
        )
        assertEquals(
            RuntimeValue.OptionVal(RuntimeValue.StringVal("v")),
            storage.execute("storage/get", listOf(RuntimeValue.StringVal("k"))),
        )
        assertEquals(
            RuntimeValue.UnitVal,
            storage.execute("storage/remove", listOf(RuntimeValue.StringVal("k"))),
        )
        assertEquals(RuntimeValue.OptionVal(null), storage.execute("storage/get", listOf(RuntimeValue.StringVal("k"))))

        val urlOpen = MockUrlOpenCapability()
        assertTrue(isAllowedExternalUrl("https://refinel.dev"))
        assertTrue(isAllowedExternalUrl("mailto:hi@refinel.dev"))
        assertTrue(isAllowedExternalUrl("tel:+1234567"))
        assertFalse(isAllowedExternalUrl("javascript:alert(1)"))
        assertFalse(isAllowedExternalUrl("file:///etc/passwd"))
        assertEquals(
            RuntimeValue.BoolVal(true),
            urlOpen.execute("url/open", listOf(RuntimeValue.StringVal("https://refinel.dev"))),
        )
        assertEquals(
            RuntimeValue.BoolVal(false),
            urlOpen.execute("url/open", listOf(RuntimeValue.StringVal("javascript:alert(1)"))),
        )
        assertEquals(listOf("https://refinel.dev"), urlOpen.openedUrls)
    }

    @Test
    fun tabsFallbackSelectsExactThenFirstEnabledThenZero() {
        fun tab(id: String, value: String, disabled: Boolean = false): RenderNode = RenderNode(
            id = id,
            kind = "tab",
            props = buildList {
                add(ResolvedProp("value", ResolvedPropValue.Str(value), PropProvenance.Literal("\"$value\"")))
                if (disabled) {
                    add(ResolvedProp("disabled", ResolvedPropValue.Bool(true), PropProvenance.Literal("true")))
                }
            },
        )

        val tabs = listOf(
            tab("t0", "disabled_first", disabled = true),
            tab("t1", "home"),
            tab("t2", "settings"),
        )
        // Exact match
        assertEquals(2, resolveActiveTabIndex(tabs, "settings"))
        assertEquals(1, resolveActiveTabIndex(tabs, "home"))
        // Unmatched / empty falls back to first enabled tab (skips disabled index 0)
        assertEquals(1, resolveActiveTabIndex(tabs, ""))
        assertEquals(1, resolveActiveTabIndex(tabs, "unknown"))
        // All disabled falls back to index 0 without crashing
        val allDisabled = listOf(
            tab("d0", "a", disabled = true),
            tab("d1", "b", disabled = true),
        )
        assertEquals(0, resolveActiveTabIndex(allDisabled, "missing"))
        // Empty tabs returns -1
        assertEquals(-1, resolveActiveTabIndex(emptyList(), "any"))
    }

    @Test
    fun maxLengthTruncatesByUnicodeScalarsNotUtf16CodeUnits() {
        // "a😀b" has 4 UTF-16 code units (a + high surrogate + low surrogate + b) but 3 Unicode scalars.
        val emojiText = "a😀b"
        assertEquals(4, emojiText.length)
        assertEquals("", refinelTruncateScalars(emojiText, 0))
        assertEquals("a", refinelTruncateScalars(emojiText, 1))
        assertEquals("a😀", refinelTruncateScalars(emojiText, 2))
        assertEquals("a😀b", refinelTruncateScalars(emojiText, 3))
        assertEquals("a😀b", refinelTruncateScalars(emojiText, 5))

        // Multi-emoji + Japanese text
        val jpEmoji = "あ😀い🚀う"
        assertEquals("あ😀い", refinelTruncateScalars(jpEmoji, 3))
        assertEquals("あ😀い🚀", refinelTruncateScalars(jpEmoji, 4))

        assertEquals(5, resolveMaxLength(ResolvedPropValue.Number(5.0)))
        assertEquals(0, resolveMaxLength(ResolvedPropValue.Number(-3.0)))
        assertNull(resolveMaxLength(null))
    }

    @Test
    fun phase2OverlaysHaveZeroFootprintAndHoistSeparately() {
        val sheetNode = RenderNode(id = "filter-sheet", kind = "sheet")
        val dialogNode = RenderNode(id = "confirm-dialog", kind = "dialog")
        val alertNode = RenderNode(id = "confirm-alert", kind = "alert")
        val textNode = RenderNode(id = "title", kind = "text")
        val root = RenderNode(
            id = "root",
            kind = "vstack",
            children = listOf(textNode, sheetNode, dialogNode, alertNode),
        )

        assertEquals(listOf("title"), filterNonOverlayChildren(root.children).map { it.id })
        assertEquals(listOf("title"), filterNonAlertChildren(root.children).map { it.id })
        assertEquals(listOf("s:title"), buildLazyListEntries(root.children).map { it.key })
        assertEquals(listOf("filter-sheet"), collectSheetNodes(root).map { it.id })
        assertEquals(listOf("confirm-dialog"), collectDialogNodes(root).map { it.id })
        assertEquals(listOf("confirm-alert"), collectAlertNodes(root).map { it.id })
    }

    @Test
    fun phase2KeyboardFlexLayoutDirectionAndTransitionHelpers() {
        assertEquals(KeyboardType.Email, resolveKeyboardType(ResolvedPropValue.Keyword(":email")))
        assertEquals(KeyboardType.Number, resolveKeyboardType(ResolvedPropValue.Keyword(":number")))
        assertEquals(KeyboardType.Decimal, resolveKeyboardType(ResolvedPropValue.Keyword(":decimal")))
        assertEquals(KeyboardType.Phone, resolveKeyboardType(ResolvedPropValue.Keyword(":phone")))
        assertEquals(KeyboardType.Uri, resolveKeyboardType(ResolvedPropValue.Keyword(":url")))
        assertEquals(KeyboardType.Text, resolveKeyboardType(ResolvedPropValue.Keyword(":default")))
        assertEquals(KeyboardType.Text, resolveKeyboardType(null))

        assertEquals(2.0f, resolveFlexWeight(ResolvedPropValue.Number(2.0))!!, 0.0001f)
        assertEquals(0.001f, resolveFlexWeight(ResolvedPropValue.Number(0.0001))!!, 0.0001f)
        assertNull(resolveFlexWeight(ResolvedPropValue.Number(0.0)))
        assertNull(resolveFlexWeight(ResolvedPropValue.Number(-1.0)))

        assertEquals(LayoutDirection.Rtl, resolveLayoutDirection(ResolvedPropValue.Keyword(":rtl")))
        assertEquals(LayoutDirection.Ltr, resolveLayoutDirection(ResolvedPropValue.Keyword(":ltr")))
        assertNull(resolveLayoutDirection(null))

        assertEquals("slide-down", resolveTransitionKind(ResolvedPropValue.Keyword(":slide-down")))
        assertEquals("fade", resolveTransitionKind(ResolvedPropValue.Keyword("fade")))
        assertNull(resolveTransitionKind(ResolvedPropValue.Keyword(":none")))
        assertNull(resolveTransitionKind(null))

        // Direct transitioned `if` child disables lazy virtualization
        val forChild = RenderNode(
            id = "list-for",
            kind = "for",
            children = listOf(RenderNode(id = "row-1", kind = "text")),
        )
        val transitionedIf = RenderNode(
            id = "banner_if",
            kind = "if",
            props = listOf(
                ResolvedProp("transition", ResolvedPropValue.Keyword(":fade"), PropProvenance.Literal(":fade")),
            ),
        )
        assertFalse(
            shouldUseLazyStack(
                stackKind = "vstack",
                scrollAxis = "vertical",
                wraps = false,
                ancestorScrollV = false,
                ancestorScrollH = false,
                children = listOf(transitionedIf, forChild),
            ),
        )
    }

    @Test
    fun deviceUuidAndClockCapabilitiesFollowContract() = runTest {
        val uuidCap = AndroidDeviceUuidCapability()
        assertTrue(uuidCap.supports("device/uuid"))
        assertFalse(uuidCap.supports("clock/now-ms"))
        val u1 = (uuidCap.execute("device/uuid", emptyList()) as RuntimeValue.StringVal).value
        val u2 = (uuidCap.execute("device/uuid", emptyList()) as RuntimeValue.StringVal).value
        val uuidV4Regex = Regex("^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$")
        assertTrue("Expected lowercase RFC 4122 v4 UUID, got: $u1", uuidV4Regex.matches(u1))
        assertTrue("Expected lowercase RFC 4122 v4 UUID, got: $u2", uuidV4Regex.matches(u2))
        assertFalse(u1 == u2)

        val clockCap = AndroidClockCapability()
        assertTrue(clockCap.supports("clock/now-ms"))
        assertFalse(clockCap.supports("device/uuid"))
        val nowMs = (clockCap.execute("clock/now-ms", emptyList()) as RuntimeValue.FloatVal).value
        assertTrue("Expected positive epoch ms, got: $nowMs", nowMs > 1_600_000_000_000.0)

        val mockUuid = MockDeviceUuidCapability { "12345678-1234-4123-8123-123456789ABC" }
        assertEquals(
            RuntimeValue.StringVal("12345678-1234-4123-8123-123456789abc"),
            mockUuid.execute("device/uuid", emptyList()),
        )
        val mockClock = MockClockCapability { 1_712_345_678_901L }
        assertEquals(
            RuntimeValue.FloatVal(1_712_345_678_901.0),
            mockClock.execute("clock/now-ms", emptyList()),
        )
    }

    @Test
    fun optionItemsResolveBothStructuredChildrenAndStringListShorthand() {
        val richChild = RenderNode(id = "opt_pro_row", kind = "hstack")
        val structuredNode = RenderNode(
            id = "plan",
            kind = "radio-group",
            children = listOf(
                RenderNode(
                    id = "opt_free",
                    kind = "option",
                    props = listOf(
                        ResolvedProp("value", ResolvedPropValue.Str("free"), PropProvenance.Literal("\"free\"")),
                        ResolvedProp("label", ResolvedPropValue.Str("Free"), PropProvenance.Literal("\"Free\"")),
                        ResolvedProp("icon", ResolvedPropValue.Icon("star"), PropProvenance.Literal(":icon/star")),
                    ),
                ),
                RenderNode(
                    id = "opt_pro",
                    kind = "option",
                    props = listOf(
                        ResolvedProp("value", ResolvedPropValue.Str("pro"), PropProvenance.Literal("\"pro\"")),
                        ResolvedProp("disabled", ResolvedPropValue.Bool(true), PropProvenance.Literal("true")),
                        ResolvedProp("weight", ResolvedPropValue.Keyword(":bold"), PropProvenance.Literal(":bold")),
                    ),
                    children = listOf(richChild),
                ),
            ),
        )
        val structuredItems = resolveOptionItems(structuredNode, emptyMap())
        assertEquals(2, structuredItems.size)
        assertEquals("opt_free", structuredItems[0].id)
        assertEquals("free", structuredItems[0].value)
        assertEquals("Free", structuredItems[0].label)
        assertEquals("star", structuredItems[0].icon)
        assertFalse(structuredItems[0].disabled)
        assertFalse(structuredItems[0].hasRichChildren)

        assertEquals("opt_pro", structuredItems[1].id)
        assertEquals("pro", structuredItems[1].value)
        assertEquals("", structuredItems[1].label)
        assertTrue(structuredItems[1].disabled)
        assertTrue(structuredItems[1].hasRichChildren)

        assertEquals("Select plan", resolveSelectedOptionLabel(structuredItems, "", "Select plan"))
        assertEquals("Free", resolveSelectedOptionLabel(structuredItems, "free", "Select plan"))
        assertEquals("pro", resolveSelectedOptionLabel(structuredItems, "pro", "Select plan"))
        assertEquals("custom", resolveSelectedOptionLabel(structuredItems, "custom", "Select plan"))

        val shorthandNode = RenderNode(id = "size_seg", kind = "segmented")
        val shorthandProps = mapOf<String, ResolvedPropValue>(
            "options" to ResolvedPropValue.StringList(listOf("S", "M", "L")),
        )
        val shorthandItems = resolveOptionItems(shorthandNode, shorthandProps)
        assertEquals(listOf("S", "M", "L"), shorthandItems.map { it.value })
        assertEquals(listOf("S", "M", "L"), shorthandItems.map { it.label })
        assertTrue(shorthandItems.all { !it.disabled && !it.hasRichChildren && it.node == null })
    }

    @Test
    fun disclosurePartsSplitHeaderFromBodyAndIgnoreOverlays() {
        val header = RenderNode(
            id = "faq_hdr",
            kind = "disclosure-header",
            children = listOf(RenderNode(id = "faq_title", kind = "text")),
        )
        val body1 = RenderNode(id = "faq_body_1", kind = "text")
        val body2 = RenderNode(id = "faq_body_2", kind = "text")
        val extraHeader = RenderNode(id = "faq_hdr_extra", kind = "disclosure-header")
        val alert = RenderNode(id = "faq_alert", kind = "alert")

        val parts = splitDisclosureParts(listOf(header, body1, alert, extraHeader, body2))
        assertEquals("faq_hdr", parts.header?.id)
        assertEquals(listOf("faq_body_1", "faq_body_2"), parts.bodyChildren.map { it.id })

        val shorthandParts = splitDisclosureParts(listOf(body1, alert))
        assertNull(shorthandParts.header)
        assertEquals(listOf("faq_body_1"), shorthandParts.bodyChildren.map { it.id })
    }

    @Test
    fun tabsPositionAndSafeIndexClampingHelpersWork() {
        assertEquals("top", resolveTabsPosition(null))
        assertEquals("top", resolveTabsPosition(ResolvedPropValue.Keyword(":top")))
        assertEquals("bottom", resolveTabsPosition(ResolvedPropValue.Keyword(":bottom")))
        assertEquals("bottom", resolveTabsPosition(ResolvedPropValue.Keyword("BOTTOM")))
        assertEquals("top", resolveTabsPosition(ResolvedPropValue.Keyword(":left")))

        assertEquals(-1, clampTabIndex(0, 0))
        assertEquals(-1, clampTabIndex(-2, 0))
        assertEquals(0, clampTabIndex(-5, 3))
        assertEquals(1, clampTabIndex(1, 3))
        assertEquals(2, clampTabIndex(99, 3))
    }

    @Test
    fun richLabelChildrenDetectPrimitiveNodesAndExcludeOverlays() {
        val emptyToggle = RenderNode(id = "t1", kind = "toggle")
        assertFalse(hasRichLabelChildren(emptyToggle))
        assertTrue(richLabelChildren(emptyToggle).isEmpty())

        val overlayOnly = RenderNode(
            id = "t2",
            kind = "checkbox",
            children = listOf(RenderNode(id = "dlg", kind = "dialog")),
        )
        assertFalse(hasRichLabelChildren(overlayOnly))

        val richLink = RenderNode(
            id = "lnk",
            kind = "link",
            children = listOf(
                RenderNode(id = "lnk_row", kind = "hstack"),
                RenderNode(id = "lnk_alert", kind = "alert"),
            ),
        )
        assertTrue(hasRichLabelChildren(richLink))
        assertEquals(listOf("lnk_row"), richLabelChildren(richLink).map { it.id })
    }

    @Test
    fun textTransformMatchesCoreWordBoundaryRules() {
        assertEquals("hello", refinelApplyTextTransform("hello", ":none"))
        assertEquals("HELLO", refinelApplyTextTransform("hello", ":uppercase"))
        assertEquals("hello", refinelApplyTextTransform("HeLLo", ":lowercase"))
        // Apostrophe is NOT a word boundary
        assertEquals("Don't Stop", refinelApplyTextTransform("don't stop", ":capitalize"))
        assertEquals("It's A Test", refinelApplyTextTransform("it's a test", "capitalize"))
        assertEquals("Hello-World", refinelApplyTextTransform("hello-world", ":capitalize"))
        assertEquals("IPhone App", refinelApplyTextTransform("iPhone app", ":capitalize"))
        assertEquals("", refinelApplyTextTransform("", ":capitalize"))

        assertEquals(
            "DON'T STOP",
            applyTextTransform("don't stop", mapOf("text-transform" to ResolvedPropValue.Keyword(":uppercase"))),
        )
        assertEquals("raw", applyTextTransform("raw", emptyMap()))
    }

    @Test
    fun transitionSpecAndSafeAreaModeHelpersWork() {
        assertNull(resolveTransitionSpec(emptyMap()))
        assertNull(resolveTransitionSpec(mapOf("transition-duration" to ResolvedPropValue.Number(0.0))))
        assertNull(resolveTransitionSpec(mapOf("transition-duration" to ResolvedPropValue.Number(-50.0))))

        val defaultEase = resolveTransitionSpec(mapOf("transition-duration" to ResolvedPropValue.Number(250.0)))
        assertNotNull(defaultEase)
        assertEquals(250, defaultEase!!.durationMs)
        assertEquals(0.33, defaultEase.bezier.x1, 1e-4)
        assertEquals(1.0, defaultEase.bezier.y1, 1e-4)

        val spring = resolveTransitionSpec(
            mapOf(
                "transition-duration" to ResolvedPropValue.Number(300.0),
                "transition-easing" to ResolvedPropValue.Keyword(":spring"),
            ),
        )
        assertNotNull(spring)
        assertEquals(1.56, spring!!.bezier.y1, 1e-4)

        val custom = resolveTransitionSpec(
            mapOf(
                "transition-duration" to ResolvedPropValue.Number(180.0),
                "transition-easing" to ResolvedPropValue.Str("cubic-bezier(0.2, 0.8, 0.2, 1)"),
            ),
        )
        assertNotNull(custom)
        assertEquals(0.2, custom!!.bezier.x1, 1e-4)
        assertEquals(0.8, custom.bezier.y1, 1e-4)

        assertEquals(RefinelSafeAreaMode.ALL_INSETS, resolveSafeAreaMode(null))
        assertEquals(RefinelSafeAreaMode.ALL_INSETS, resolveSafeAreaMode(ResolvedPropValue.Bool(false)))
        assertEquals(RefinelSafeAreaMode.ALL_INSETS, resolveSafeAreaMode(ResolvedPropValue.Keyword(":none")))
        assertEquals(RefinelSafeAreaMode.IGNORE_ALL, resolveSafeAreaMode(ResolvedPropValue.Bool(true)))
        assertEquals(RefinelSafeAreaMode.IGNORE_ALL, resolveSafeAreaMode(ResolvedPropValue.Keyword(":all")))
        assertEquals(RefinelSafeAreaMode.IGNORE_TOP, resolveSafeAreaMode(ResolvedPropValue.Keyword(":top")))
        assertEquals(RefinelSafeAreaMode.IGNORE_BOTTOM, resolveSafeAreaMode(ResolvedPropValue.Keyword(":bottom")))
        assertEquals(RefinelSafeAreaMode.IGNORE_HORIZONTAL, resolveSafeAreaMode(ResolvedPropValue.Keyword(":horizontal")))
        assertEquals(RefinelSafeAreaMode.IGNORE_VERTICAL, resolveSafeAreaMode(ResolvedPropValue.Keyword(":vertical")))
    }
}
