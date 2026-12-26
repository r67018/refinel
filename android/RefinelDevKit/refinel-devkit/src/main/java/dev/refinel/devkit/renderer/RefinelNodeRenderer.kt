package dev.refinel.devkit.renderer

import android.graphics.BitmapFactory
import android.graphics.BlurMaskFilter
import android.graphics.RectF
import android.graphics.Typeface
import android.os.Build
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.MutableTransitionState
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.rememberTransition
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.slideOutVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.ArrowDropDown
import androidx.compose.material.icons.rounded.Home
import androidx.compose.material.icons.rounded.Person
import androidx.compose.material.icons.rounded.Notifications
import androidx.compose.material.icons.rounded.Email
import androidx.compose.material.icons.rounded.DateRange
import androidx.compose.material.icons.rounded.PhotoCamera
import androidx.compose.material.icons.rounded.Image
import androidx.compose.material.icons.rounded.Download
import androidx.compose.material.icons.rounded.Upload
import androidx.compose.material.icons.rounded.Link
import androidx.compose.material.icons.rounded.Lock
import androidx.compose.material.icons.rounded.Visibility
import androidx.compose.material.icons.rounded.AccessTime
import androidx.compose.material.icons.rounded.PlayArrow
import androidx.compose.material.icons.rounded.Pause
import androidx.compose.material.icons.rounded.Bookmark
import androidx.compose.material.icons.rounded.Folder
import androidx.compose.material.icons.rounded.InsertDriveFile
import androidx.compose.material.icons.rounded.Menu
import androidx.compose.material.icons.rounded.WbSunny
import androidx.compose.material.icons.rounded.DarkMode
import androidx.compose.material.icons.rounded.Cloud
import androidx.compose.material.icons.rounded.Wifi
import androidx.compose.material.icons.rounded.BatteryFull
import androidx.compose.material.icons.rounded.Send
import androidx.compose.material.icons.rounded.ShoppingCart
import androidx.compose.material.icons.rounded.CreditCard
import androidx.compose.material.icons.rounded.CardGiftcard
import androidx.compose.material.icons.rounded.EmojiEvents
import androidx.compose.material.icons.rounded.Flag
import androidx.compose.material.icons.rounded.LocationOn
import androidx.compose.material.icons.rounded.Phone
import androidx.compose.material.icons.rounded.Face
import androidx.compose.material.icons.rounded.ArrowBack
import androidx.compose.material.icons.rounded.ArrowUpward
import androidx.compose.material.icons.rounded.ArrowDownward
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.ArrowForward
import androidx.compose.material.icons.rounded.AutoAwesome
import androidx.compose.material.icons.rounded.Check
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.ContentCopy
import androidx.compose.material.icons.rounded.Delete
import androidx.compose.material.icons.rounded.Edit
import androidx.compose.material.icons.rounded.Favorite
import androidx.compose.material.icons.rounded.Info
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.Search
import androidx.compose.material.icons.rounded.Settings
import androidx.compose.material.icons.rounded.Share
import androidx.compose.material.icons.rounded.Star
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CheckboxDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DatePicker
import androidx.compose.material3.DatePickerDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.NavigationBarItemDefaults
import androidx.compose.material3.RadioButton
import androidx.compose.material3.RadioButtonDefaults
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SelectableDates
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Tab
import androidx.compose.material3.TabRow
import androidx.compose.material3.TabRowDefaults
import androidx.compose.material3.TabRowDefaults.tabIndicatorOffset
import androidx.compose.material3.TextButton
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.material3.rememberDatePickerState
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.blur
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Paint
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawOutline
import androidx.compose.ui.graphics.drawscope.Fill
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.compose.ui.zIndex
import dev.refinel.devkit.animation.RefinelAnimationEasing
import dev.refinel.devkit.animation.RefinelCubicBezier
import dev.refinel.devkit.capabilities.isAllowedExternalUrl
import dev.refinel.devkit.protocol.ResolvedPropValue.ResolvedIconShape
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File
import java.net.URL
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneOffset
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.round
import kotlin.math.sin
import dev.refinel.devkit.protocol.RefinelRgba
import dev.refinel.devkit.protocol.RenderNode
import dev.refinel.devkit.protocol.ResolvedPropValue
import dev.refinel.devkit.protocol.RuntimeValue
import dev.refinel.devkit.transport.RefinelUiState

/** Abstract `:icon/<name>` mapper matching `refinel-target-compose` 100% using Material Symbols Rounded. */
object RefinelIcons {
    val knownNames: List<String> = listOf(
        "copy",
        "plus",
        "check",
        "trash",
        "edit",
        "search",
        "settings",
        "close",
        "arrow-right",
        "sparkles",
        "refresh",
        "share",
        "heart",
        "star",
        "info",
    )

    fun normalize(raw: String): String {
        val cleaned = raw.trim().lowercase()
        return when {
            cleaned.startsWith(":icon/") -> cleaned.removePrefix(":icon/")
            cleaned.startsWith("icon/") -> cleaned.removePrefix("icon/")
            cleaned.startsWith(":") -> cleaned.removePrefix(":")
            else -> cleaned
        }
    }

    @Suppress("DEPRECATION")
    fun vectorFor(abstractName: String): ImageVector = when (normalize(abstractName)) {
        "copy" -> Icons.Rounded.ContentCopy
        "plus" -> Icons.Rounded.Add
        "check" -> Icons.Rounded.Check
        "trash" -> Icons.Rounded.Delete
        "edit" -> Icons.Rounded.Edit
        "search" -> Icons.Rounded.Search
        "settings" -> Icons.Rounded.Settings
        "close" -> Icons.Rounded.Close
        "arrow-right" -> Icons.Rounded.ArrowForward
        "sparkles" -> Icons.Rounded.AutoAwesome
        "refresh" -> Icons.Rounded.Refresh
        "share" -> Icons.Rounded.Share
        "heart" -> Icons.Rounded.Favorite
        "star" -> Icons.Rounded.Star
        "info" -> Icons.Rounded.Info
        "house", "home" -> Icons.Rounded.Home
        "user" -> Icons.Rounded.Person
        "bell" -> Icons.Rounded.Notifications
        "mail" -> Icons.Rounded.Email
        "calendar" -> Icons.Rounded.DateRange
        "camera" -> Icons.Rounded.PhotoCamera
        "image" -> Icons.Rounded.Image
        "download" -> Icons.Rounded.Download
        "upload" -> Icons.Rounded.Upload
        "link" -> Icons.Rounded.Link
        "lock" -> Icons.Rounded.Lock
        "eye" -> Icons.Rounded.Visibility
        "clock" -> Icons.Rounded.AccessTime
        "play" -> Icons.Rounded.PlayArrow
        "pause" -> Icons.Rounded.Pause
        "bookmark" -> Icons.Rounded.Bookmark
        "folder" -> Icons.Rounded.Folder
        "file" -> Icons.Rounded.InsertDriveFile
        "menu" -> Icons.Rounded.Menu
        "sun" -> Icons.Rounded.WbSunny
        "moon" -> Icons.Rounded.DarkMode
        "cloud" -> Icons.Rounded.Cloud
        "wifi" -> Icons.Rounded.Wifi
        "battery" -> Icons.Rounded.BatteryFull
        "send" -> Icons.Rounded.Send
        "shopping-cart" -> Icons.Rounded.ShoppingCart
        "credit-card" -> Icons.Rounded.CreditCard
        "gift" -> Icons.Rounded.CardGiftcard
        "trophy" -> Icons.Rounded.EmojiEvents
        "flag" -> Icons.Rounded.Flag
        "map-pin" -> Icons.Rounded.LocationOn
        "phone" -> Icons.Rounded.Phone
        "smile" -> Icons.Rounded.Face
        "arrow-left" -> Icons.Rounded.ArrowBack
        "arrow-up" -> Icons.Rounded.ArrowUpward
        "arrow-down" -> Icons.Rounded.ArrowDownward
        "square-pen" -> Icons.Rounded.Edit
        "x" -> Icons.Rounded.Close
        "refresh-cw" -> Icons.Rounded.Refresh
        else -> Icons.Rounded.Info
    }
}

/** Typography helpers matching `refinel-target-compose` font family, weight, and alignment rules. */
object RefinelTypography {
    fun normalizeKeyword(raw: String?): String? {
        val trimmed = raw?.trim().orEmpty()
        if (trimmed.isEmpty()) return null
        return trimmed.removePrefix(":")
    }

    fun fontWeight(keyword: String?, defaultWeight: FontWeight = FontWeight.Normal): FontWeight =
        when (normalizeKeyword(keyword)?.lowercase()) {
            "ultra-light", "ultralight" -> FontWeight.ExtraLight
            "thin" -> FontWeight.Thin
            "light" -> FontWeight.Light
            "regular" -> FontWeight.Normal
            "medium" -> FontWeight.Medium
            "semibold", "semi-bold" -> FontWeight.SemiBold
            "bold" -> FontWeight.Bold
            "heavy" -> FontWeight.ExtraBold
            "black" -> FontWeight.Black
            else -> defaultWeight
        }

    fun fontFamily(prop: ResolvedPropValue?): FontFamily = when (prop) {
        is ResolvedPropValue.Keyword -> when (normalizeKeyword(prop.value)?.lowercase()) {
            "rounded" -> FontFamily.SansSerif
            "serif" -> FontFamily.Serif
            "mono", "monospaced" -> FontFamily.Monospace
            else -> FontFamily.Default
        }
        is ResolvedPropValue.Str -> {
            val trimmed = prop.value.trim()
            if (trimmed.isNotEmpty()) {
                FontFamily(Typeface.create(trimmed, Typeface.NORMAL))
            } else {
                FontFamily.Default
            }
        }
        else -> FontFamily.Default
    }

    fun textAlign(keyword: String?): TextAlign = when (normalizeKeyword(keyword)?.lowercase()) {
        "leading", "left" -> TextAlign.Start
        "trailing", "right" -> TextAlign.End
        "center" -> TextAlign.Center
        else -> TextAlign.Start
    }
}

fun RefinelRgba.toComposeColor(): Color = Color(red = red, green = green, blue = blue, alpha = alpha)

fun parseRefinelHexColor(hex: String): Color? = RefinelRgba.parseHex(hex)?.toComposeColor()

private sealed interface RefinelFlexScope {
    data class Row(val scope: RowScope) : RefinelFlexScope
    data class Column(val scope: ColumnScope) : RefinelFlexScope
}

/**
 * Recursively renders a Refinel [RenderNode] tree with visual parity to `refinel-target-compose`.
 * Merges 60fps remote `PreviewPatch` overlays without disturbing live runtime state.
 */
@Composable
fun RefinelNodeRenderer(
    node: RenderNode,
    uiState: RefinelUiState,
    isRoot: Boolean = false,
    onInvokeAction: (String, List<RuntimeValue>) -> Unit = { _, _ -> },
    onInvokeEvent: (String, String) -> Unit = { _, _ -> },
    onSetState: (String, RuntimeValue) -> Unit = { _, _ -> },
    ancestorScrollV: Boolean = false,
    ancestorScrollH: Boolean = false,
    assetBaseUrl: String? = null,
) {
    RefinelNodeRendererImpl(
        node = node,
        uiState = uiState,
        isRoot = isRoot,
        onInvokeAction = onInvokeAction,
        onInvokeEvent = onInvokeEvent,
        onSetState = onSetState,
        ancestorScrollV = ancestorScrollV,
        ancestorScrollH = ancestorScrollH,
        assetBaseUrl = assetBaseUrl,
        parentFlexScope = null,
    )
}

@Composable
private fun RefinelNodeRendererImpl(
    node: RenderNode,
    uiState: RefinelUiState,
    isRoot: Boolean,
    onInvokeAction: (String, List<RuntimeValue>) -> Unit,
    onInvokeEvent: (String, String) -> Unit,
    onSetState: (String, RuntimeValue) -> Unit,
    ancestorScrollV: Boolean,
    ancestorScrollH: Boolean,
    assetBaseUrl: String?,
    parentFlexScope: RefinelFlexScope?,
) {
    val isDark = isSystemInDarkTheme()
    val defaultForeground = if (isDark) Color(0xFFF8FAFC) else Color(0xFF0F172A)

    val props: Map<String, ResolvedPropValue> = remember(
        node,
        uiState.remotePreviewOverrides,
    ) {
        uiState.effectiveProps(node)
    }

    if ((props["visible"] as? ResolvedPropValue.Bool)?.value == false) {
        return
    }

    if (isOverlayNode(node)) {
        // Overlays (`sheet`, `dialog`, `alert`) have zero layout footprint and are hoisted at root.
        return
    }

    val effectiveKind = when {
        node.kind == "vstack" || node.kind == "hstack" -> when (keywordValue(props["direction"])?.lowercase()) {
            "horizontal" -> "hstack"
            "vertical" -> "vstack"
            else -> node.kind
        }
        else -> node.kind
    }

    when (effectiveKind) {
        "vstack" -> {
            val visibleChildren = filterNonOverlayChildren(node.children)
            val anchor = alignAnchor(keywordValue(props["align"]))
            val alignment = when (anchor.horizontal) {
                0 -> Alignment.Start
                2 -> Alignment.End
                else -> Alignment.CenterHorizontally
            }
            val arrangementAlignment = when (anchor.vertical) {
                0 -> Alignment.Top
                2 -> Alignment.Bottom
                else -> Alignment.CenterVertically
            }
            val spacing = (numberValue(props["gap"]) ?: 0.0).dp
            val verticalArrangement = when (keywordValue(props["justify"])?.lowercase()) {
                "space-between", "between" -> Arrangement.SpaceBetween
                "space-around", "around" -> Arrangement.SpaceAround
                "space-evenly", "evenly" -> Arrangement.SpaceEvenly
                "start", "top" -> Arrangement.spacedBy(spacing, alignment = Alignment.Top)
                "center" -> Arrangement.spacedBy(spacing, alignment = Alignment.CenterVertically)
                "end", "bottom" -> Arrangement.spacedBy(spacing, alignment = Alignment.Bottom)
                else -> Arrangement.spacedBy(spacing, alignment = arrangementAlignment)
            }
            val scrollAxis = resolveScrollAxis(props["scroll"])
            val scrollsVertically = scrollAxis in setOf("vertical", "y", "both", "xy")
            val refreshAction = if (scrollsVertically) actionValue(props["on-refresh"]) else null
            val useLazy = shouldUseLazyStack(
                stackKind = "vstack",
                scrollAxis = scrollAxis,
                wraps = false,
                ancestorScrollV = ancestorScrollV,
                ancestorScrollH = ancestorScrollH,
                children = visibleChildren,
            )
            val childScrollV = ancestorScrollV || scrollsVertically
            val childScrollH = ancestorScrollH || scrollAxis in setOf("horizontal", "x", "both", "xy")
            val contentBody: @Composable (Modifier) -> Unit = { containerMod ->
                if (useLazy) {
                    val entries = remember(visibleChildren) { buildLazyListEntries(visibleChildren) }
                    LazyColumn(
                        modifier = containerMod,
                        verticalArrangement = verticalArrangement,
                        horizontalAlignment = alignment,
                    ) {
                        items(items = entries, key = { it.key }) { entry ->
                            RefinelNodeRendererImpl(
                                node = entry.node,
                                uiState = uiState,
                                isRoot = false,
                                onInvokeAction = onInvokeAction,
                                onInvokeEvent = onInvokeEvent,
                                onSetState = onSetState,
                                ancestorScrollV = true,
                                ancestorScrollH = childScrollH,
                                assetBaseUrl = assetBaseUrl,
                                parentFlexScope = null,
                            )
                        }
                    }
                } else {
                    Column(
                        modifier = containerMod,
                        verticalArrangement = verticalArrangement,
                        horizontalAlignment = alignment,
                    ) {
                        val childFlexScope = if (!scrollsVertically) RefinelFlexScope.Column(this) else null
                        visibleChildren.forEach { child ->
                            key(child.id) {
                                RefinelNodeRendererImpl(
                                    node = child,
                                    uiState = uiState,
                                    isRoot = false,
                                    onInvokeAction = onInvokeAction,
                                    onInvokeEvent = onInvokeEvent,
                                    onSetState = onSetState,
                                    ancestorScrollV = childScrollV,
                                    ancestorScrollH = childScrollH,
                                    assetBaseUrl = assetBaseUrl,
                                    parentFlexScope = childFlexScope,
                                )
                            }
                        }
                    }
                }
            }
            WithLayoutDirection(props["layout-direction"]) {
                if (refreshAction != null) {
                    val outerMod = buildPullToRefreshOuterModifier(
                        props = props,
                        isRoot = isRoot,
                        replayKey = uiState.animationReplayToken(node),
                        parentFlexScope = parentFlexScope,
                        defaultFillWidth = false,
                    )
                    val innerMod = buildContainerModifier(
                        props = props,
                        isRoot = isRoot,
                        isDark = isDark,
                        nodeId = node.id,
                        replayKey = uiState.animationReplayToken(node),
                        onInvokeAction = onInvokeAction,
                        applyScroll = !useLazy,
                        parentFlexScope = null,
                        applyOuterLayout = false,
                        fillParentInPullRefresh = isRoot ||
                            hasExplicitHeight(props) ||
                            (parentFlexScope is RefinelFlexScope.Column && resolveFlexWeight(props["flex"]) != null),
                    )
                    RefinelPullToRefreshHost(
                        nodeId = node.id,
                        refreshAction = refreshAction,
                        outerModifier = outerMod,
                        onInvokeAction = onInvokeAction,
                    ) {
                        contentBody(innerMod)
                    }
                } else {
                    val modifier = buildContainerModifier(
                        props = props,
                        isRoot = isRoot,
                        isDark = isDark,
                        nodeId = node.id,
                        replayKey = uiState.animationReplayToken(node),
                        onInvokeAction = onInvokeAction,
                        applyScroll = !useLazy,
                        parentFlexScope = parentFlexScope,
                    )
                    contentBody(modifier)
                }
            }
        }

        "hstack" -> {
            val visibleChildren = filterNonOverlayChildren(node.children)
            val alignKw = keywordValue(props["align"])
            val anchor = if (alignKw == null) AlignAnchor(0, 1) else alignAnchor(alignKw)
            val alignment = when (anchor.vertical) {
                0 -> Alignment.Top
                2 -> Alignment.Bottom
                else -> Alignment.CenterVertically
            }
            val arrangementAlignment = when (anchor.horizontal) {
                0 -> Alignment.Start
                2 -> Alignment.End
                else -> Alignment.CenterHorizontally
            }
            val spacing = (numberValue(props["gap"]) ?: 0.0).dp
            val horizontalArrangement = when (keywordValue(props["justify"])?.lowercase()) {
                "space-between", "between" -> Arrangement.SpaceBetween
                "space-around", "around" -> Arrangement.SpaceAround
                "space-evenly", "evenly" -> Arrangement.SpaceEvenly
                "start", "leading", "left" -> Arrangement.spacedBy(spacing, alignment = Alignment.Start)
                "center" -> Arrangement.spacedBy(spacing, alignment = Alignment.CenterHorizontally)
                "end", "trailing", "right" -> Arrangement.spacedBy(spacing, alignment = Alignment.End)
                else -> Arrangement.spacedBy(spacing, alignment = arrangementAlignment)
            }
            val wraps = when (val w = props["wrap"]) {
                is ResolvedPropValue.Bool -> w.value
                is ResolvedPropValue.Keyword -> w.value.trimStart(':').equals("wrap", ignoreCase = true)
                else -> false
            }
            val scrollAxis = resolveScrollAxis(props["scroll"])
            val scrollsHorizontally = scrollAxis in setOf("horizontal", "x", "both", "xy")
            val useLazy = shouldUseLazyStack(
                stackKind = "hstack",
                scrollAxis = scrollAxis,
                wraps = wraps,
                ancestorScrollV = ancestorScrollV,
                ancestorScrollH = ancestorScrollH,
                children = visibleChildren,
            )
            val childScrollV = ancestorScrollV || scrollAxis in setOf("vertical", "y", "both", "xy")
            val childScrollH = ancestorScrollH || scrollsHorizontally
            WithLayoutDirection(props["layout-direction"]) {
                val modifier = buildContainerModifier(
                    props = props,
                    isRoot = isRoot,
                    isDark = isDark,
                    nodeId = node.id,
                    replayKey = uiState.animationReplayToken(node),
                    onInvokeAction = onInvokeAction,
                    applyScroll = !useLazy,
                    parentFlexScope = parentFlexScope,
                )
                if (useLazy) {
                    val entries = remember(visibleChildren) { buildLazyListEntries(visibleChildren) }
                    LazyRow(
                        modifier = modifier,
                        horizontalArrangement = horizontalArrangement,
                        verticalAlignment = alignment,
                    ) {
                        items(items = entries, key = { it.key }) { entry ->
                            RefinelNodeRendererImpl(
                                node = entry.node,
                                uiState = uiState,
                                isRoot = false,
                                onInvokeAction = onInvokeAction,
                                onInvokeEvent = onInvokeEvent,
                                onSetState = onSetState,
                                ancestorScrollV = childScrollV,
                                ancestorScrollH = true,
                                assetBaseUrl = assetBaseUrl,
                                parentFlexScope = null,
                            )
                        }
                    }
                } else if (wraps) {
                    @OptIn(ExperimentalLayoutApi::class)
                    FlowRow(
                        modifier = modifier,
                        horizontalArrangement = horizontalArrangement,
                        verticalArrangement = Arrangement.spacedBy(spacing),
                    ) {
                        visibleChildren.forEach { child ->
                            key(child.id) {
                                RefinelNodeRendererImpl(
                                    node = child,
                                    uiState = uiState,
                                    isRoot = false,
                                    onInvokeAction = onInvokeAction,
                                    onInvokeEvent = onInvokeEvent,
                                    onSetState = onSetState,
                                    ancestorScrollV = childScrollV,
                                    ancestorScrollH = childScrollH,
                                    assetBaseUrl = assetBaseUrl,
                                    parentFlexScope = null,
                                )
                            }
                        }
                    }
                } else {
                    Row(
                        modifier = modifier,
                        horizontalArrangement = horizontalArrangement,
                        verticalAlignment = alignment,
                    ) {
                        val childFlexScope = if (!scrollsHorizontally) RefinelFlexScope.Row(this) else null
                        visibleChildren.forEach { child ->
                            key(child.id) {
                                RefinelNodeRendererImpl(
                                    node = child,
                                    uiState = uiState,
                                    isRoot = false,
                                    onInvokeAction = onInvokeAction,
                                    onInvokeEvent = onInvokeEvent,
                                    onSetState = onSetState,
                                    ancestorScrollV = childScrollV,
                                    ancestorScrollH = childScrollH,
                                    assetBaseUrl = assetBaseUrl,
                                    parentFlexScope = childFlexScope,
                                )
                            }
                        }
                    }
                }
            }
        }

        "box", "zstack" -> {
            val visibleChildren = filterNonOverlayChildren(node.children)
            val anchor = alignAnchor(keywordValue(props["align"]))
            val alignment = when (anchor.horizontal to anchor.vertical) {
                0 to 1 -> Alignment.CenterStart
                2 to 1 -> Alignment.CenterEnd
                1 to 0 -> Alignment.TopCenter
                1 to 2 -> Alignment.BottomCenter
                0 to 0 -> Alignment.TopStart
                2 to 0 -> Alignment.TopEnd
                0 to 2 -> Alignment.BottomStart
                2 to 2 -> Alignment.BottomEnd
                else -> Alignment.Center
            }
            val scrollAxis = resolveScrollAxis(props["scroll"])
            val scrollsVertically = scrollAxis in setOf("vertical", "y", "both", "xy")
            val refreshAction = if (scrollsVertically) actionValue(props["on-refresh"]) else null
            val childScrollV = ancestorScrollV || scrollsVertically
            val childScrollH = ancestorScrollH || scrollAxis in setOf("horizontal", "x", "both", "xy")
            val contentBody: @Composable (Modifier) -> Unit = { containerMod ->
                Box(
                    modifier = containerMod,
                    contentAlignment = alignment,
                ) {
                    visibleChildren.forEach { child ->
                        key(child.id) {
                            RefinelNodeRendererImpl(
                                node = child,
                                uiState = uiState,
                                isRoot = false,
                                onInvokeAction = onInvokeAction,
                                onInvokeEvent = onInvokeEvent,
                                onSetState = onSetState,
                                ancestorScrollV = childScrollV,
                                ancestorScrollH = childScrollH,
                                assetBaseUrl = assetBaseUrl,
                                parentFlexScope = null,
                            )
                        }
                    }
                }
            }
            WithLayoutDirection(props["layout-direction"]) {
                if (refreshAction != null) {
                    val outerMod = buildPullToRefreshOuterModifier(
                        props = props,
                        isRoot = isRoot,
                        replayKey = uiState.animationReplayToken(node),
                        parentFlexScope = parentFlexScope,
                        defaultFillWidth = false,
                    )
                    val innerMod = buildContainerModifier(
                        props = props,
                        isRoot = isRoot,
                        isDark = isDark,
                        nodeId = node.id,
                        replayKey = uiState.animationReplayToken(node),
                        onInvokeAction = onInvokeAction,
                        parentFlexScope = null,
                        applyOuterLayout = false,
                        fillParentInPullRefresh = isRoot ||
                            hasExplicitHeight(props) ||
                            (parentFlexScope is RefinelFlexScope.Column && resolveFlexWeight(props["flex"]) != null),
                        sourceId = node.editableNodeId,
                        hasTapTrigger = uiState.hasAnimationTrigger("tap", node.editableNodeId),
                        onInvokeEvent = onInvokeEvent,
                    )
                    RefinelPullToRefreshHost(
                        nodeId = node.id,
                        refreshAction = refreshAction,
                        outerModifier = outerMod,
                        onInvokeAction = onInvokeAction,
                    ) {
                        contentBody(innerMod)
                    }
                } else {
                    val modifier = buildContainerModifier(
                        props = props,
                        isRoot = isRoot,
                        isDark = isDark,
                        nodeId = node.id,
                        replayKey = uiState.animationReplayToken(node),
                        onInvokeAction = onInvokeAction,
                        parentFlexScope = parentFlexScope,
                        sourceId = node.editableNodeId,
                        hasTapTrigger = uiState.hasAnimationTrigger("tap", node.editableNodeId),
                        onInvokeEvent = onInvokeEvent,
                    )
                    contentBody(modifier)
                }
            }
        }

        "spacer" -> {
            val hasWidth = props.containsKey("width")
            val hasHeight = props.containsKey("height")
            val hasExplicitSize = hasWidth || hasHeight
            var spacerMod: Modifier = Modifier
            if (props.containsKey("flex")) {
                spacerMod = spacerMod.applyFlexWeight(props, parentFlexScope)
            } else {
                when {
                    parentFlexScope is RefinelFlexScope.Row && !hasWidth ->
                        with(parentFlexScope.scope) { spacerMod = spacerMod.weight(1f) }
                    parentFlexScope is RefinelFlexScope.Column && !hasHeight ->
                        with(parentFlexScope.scope) { spacerMod = spacerMod.weight(1f) }
                }
            }
            if (hasExplicitSize) {
                spacerMod = spacerMod.applySizeModifiers(props, false, parentFlexScope = parentFlexScope)
            }
            Spacer(modifier = spacerMod.testTag(node.id))
        }

        "text" -> {
            val rawTextValue = stringValue(props["value"]) ?: ""
            val textValue = applyTextTransform(rawTextValue, props)
            val iconProp = props["icon"]
            val iconName = iconValue(iconProp)
            val sizeNum = numberValue(props["size"]) ?: 16.0
            val fontWeight = RefinelTypography.fontWeight(keywordValue(props["weight"]), FontWeight.Normal)
            val fontFamily = RefinelTypography.fontFamily(props["font"])
            val transitionSpec = resolveTransitionSpec(props)
            val fg = animateRefinelColor(
                colorValue(props["color"], isDark) ?: defaultForeground,
                transitionSpec,
                "color",
            )
            val alignKw = keywordValue(props["align"])
            val maxLinesProp = numberValue(props["max-lines"])?.toInt()?.coerceAtLeast(1)
            val wrap = if (maxLinesProp != null) {
                RefinelTextWrapSpec(true, maxLinesProp, TextOverflow.Ellipsis)
            } else {
                textWrapSpec(props["wrap"])
            }
            val lineHeightSp = resolvedLineHeightSp(props["line-height"], sizeNum)
            val letterSpacingSp = numberValue(props["letter-spacing"])?.sp ?: TextUnit.Unspecified
            val textDecoration = resolvedTextDecoration(props)
            val isItalic = boolValue(props["italic"]) == true
            val isTabularNums = boolValue(props["tabular-nums"]) == true
            val style = TextStyle(
                fontSize = sizeNum.sp,
                fontWeight = fontWeight,
                fontFamily = fontFamily,
                fontStyle = if (isItalic) FontStyle.Italic else FontStyle.Normal,
                fontFeatureSettings = if (isTabularNums) "tnum" else null,
                color = fg,
                lineHeight = lineHeightSp,
                letterSpacing = letterSpacingSp,
                textDecoration = textDecoration,
                textAlign = if (alignKw != null) RefinelTypography.textAlign(alignKw) else TextAlign.Unspecified,
            )
            val sourceId = node.editableNodeId
            val hasTapTrigger = uiState.hasAnimationTrigger("tap", sourceId)
            val modifier = buildLeafModifier(
                props = props,
                isRoot = isRoot,
                isDark = isDark,
                nodeId = node.id,
                replayKey = uiState.animationReplayToken(node),
                defaultHorizontalPadding = null,
                defaultVerticalPadding = null,
                alwaysClip = false,
                parentFlexScope = parentFlexScope,
            ).refinelGestureClickable(
                props = props,
                onInvokeAction = onInvokeAction,
                sourceId = sourceId,
                hasTapTrigger = hasTapTrigger,
                onInvokeEvent = onInvokeEvent,
            )
            val hasSpans = node.children.isNotEmpty()
            if (hasSpans) {
                val annotated = buildRichAnnotatedString(
                    children = node.children,
                    uiState = uiState,
                    isDark = isDark,
                    baseText = textValue,
                    parentFg = fg,
                    parentProps = props,
                )
                if (iconName != null) {
                    Row(
                        modifier = modifier,
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        RefinelResolvedIcon(
                            prop = iconProp,
                            fallbackName = iconName,
                            size = sizeNum.dp,
                            color = fg,
                        )
                        BasicText(
                            text = annotated,
                            style = style,
                            softWrap = wrap.softWrap,
                            maxLines = wrap.maxLines,
                            overflow = wrap.overflow,
                        )
                    }
                } else {
                    BasicText(
                        text = annotated,
                        style = style,
                        modifier = modifier,
                        softWrap = wrap.softWrap,
                        maxLines = wrap.maxLines,
                        overflow = wrap.overflow,
                    )
                }
            } else if (iconName != null) {
                if (textValue.isEmpty()) {
                    Box(
                        modifier = modifier,
                        contentAlignment = Alignment.Center,
                    ) {
                        RefinelResolvedIcon(
                            prop = iconProp,
                            fallbackName = iconName,
                            size = sizeNum.dp,
                            color = fg,
                        )
                    }
                } else {
                    Row(
                        modifier = modifier,
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        RefinelResolvedIcon(
                            prop = iconProp,
                            fallbackName = iconName,
                            size = sizeNum.dp,
                            color = fg,
                        )
                        BasicText(
                            text = textValue,
                            style = style,
                            softWrap = wrap.softWrap,
                            maxLines = wrap.maxLines,
                            overflow = wrap.overflow,
                        )
                    }
                }
            } else {
                BasicText(
                    text = textValue,
                    style = style,
                    modifier = modifier,
                    softWrap = wrap.softWrap,
                    maxLines = wrap.maxLines,
                    overflow = wrap.overflow,
                )
            }
        }

        "icon" -> {
            val iconProp = props["icon"]
            val iconName = iconValue(iconProp) ?: ""
            val sizeNum = numberValue(props["size"]) ?: 24.0
            val transitionSpec = resolveTransitionSpec(props)
            val fg = animateRefinelColor(
                colorValue(props["color"], isDark) ?: defaultForeground,
                transitionSpec,
                "color",
            )
            val sourceId = node.editableNodeId
            val hasTapTrigger = uiState.hasAnimationTrigger("tap", sourceId)
            val modifier = buildLeafModifier(
                props = props,
                isRoot = isRoot,
                isDark = isDark,
                nodeId = node.id,
                replayKey = uiState.animationReplayToken(node),
                defaultHorizontalPadding = null,
                defaultVerticalPadding = null,
                alwaysClip = false,
                parentFlexScope = parentFlexScope,
            ).refinelGestureClickable(
                props = props,
                onInvokeAction = onInvokeAction,
                sourceId = sourceId,
                hasTapTrigger = hasTapTrigger,
                onInvokeEvent = onInvokeEvent,
            )
            Box(
                modifier = modifier,
                contentAlignment = Alignment.Center,
            ) {
                RefinelResolvedIcon(
                    prop = iconProp,
                    fallbackName = iconName,
                    size = sizeNum.dp,
                    color = fg,
                )
            }
        }

        "span" -> Unit

        "button" -> {
            val rawLabelText = stringValue(props["label"]) ?: ""
            val labelText = applyTextTransform(rawLabelText, props)
            val iconProp = props["icon"]
            val iconName = iconValue(iconProp)
            val sizeNum = numberValue(props["size"]) ?: 16.0
            val fontWeight = RefinelTypography.fontWeight(keywordValue(props["weight"]), FontWeight.Medium)
            val fontFamily = RefinelTypography.fontFamily(props["font"])
            val isItalic = boolValue(props["italic"]) == true
            val isTabularNums = boolValue(props["tabular-nums"]) == true
            val disabled = boolValue(props["disabled"]) == true
            val transitionSpec = resolveTransitionSpec(props)
            val fg = animateRefinelColor(
                (colorValue(props["color"], isDark) ?: defaultForeground)
                    .let { if (disabled) it.copy(alpha = it.alpha * 0.5f) else it },
                transitionSpec,
                "color",
            )
            val radii = animatedCornerRadii(props, transitionSpec = transitionSpec)
            val shape = radii.toShape()
            val shouldClip = boolValue(props["clip"]) ?: true
            val action = actionValue(props["on-tap"])
            val sourceId = node.editableNodeId
            val hasTapTrigger = uiState.hasAnimationTrigger("tap", sourceId)

            val marginEdges = resolvedMarginEdges(props)
            var modifier: Modifier = Modifier
            if (marginEdges.anyPositive) {
                modifier = modifier.padding(
                    start = marginEdges.left.dp,
                    top = marginEdges.top.dp,
                    end = marginEdges.right.dp,
                    bottom = marginEdges.bottom.dp,
                )
            }
            modifier = modifier
                .applyFlexWeight(props, parentFlexScope)
                .refinelZIndex(props)
                .refinelMotion(props, uiState.animationReplayToken(node))
                .applySizeModifiers(props, isRoot, parentFlexScope = parentFlexScope)
                .refinelOffset(props, transitionSpec)
                .refinelShadow(props, isDark, radii, transitionSpec)
            if (shouldClip) {
                modifier = modifier.clip(shape)
            }
            modifier = modifier.refinelBackground(props, isDark, transitionSpec)
            modifier = modifier.refinelBorder(props, isDark, radii, transitionSpec)
            modifier = modifier.clickable(enabled = !disabled) {
                if (action != null) {
                    onInvokeAction(action.name, action.args)
                }
                if (hasTapTrigger) {
                    onInvokeEvent("tap", sourceId)
                }
            }
            modifier = modifier.refinelSafeAreaPadding(props, isRoot)
            val isIconOnly = iconName != null && rawLabelText.isEmpty()
            val hasExplicitSize = numberValue(props["width"]) != null || percentValue(props["width"]) != null || numberValue(props["height"]) != null || percentValue(props["height"]) != null
            val defaultPadH = when {
                isIconOnly && hasExplicitSize -> 0.0
                isIconOnly -> 10.0
                else -> 16.0
            }
            val defaultPadV = when {
                isIconOnly && hasExplicitSize -> 0.0
                isIconOnly -> 10.0
                else -> 10.0
            }
            val padEdges = resolvedPaddingEdges(props, defaultH = defaultPadH, defaultV = defaultPadV)
            modifier = modifier
                .refinelVisualEffects(props, transitionSpec)
                .refinelAccessibility(props)
                .testTag(node.id)
            modifier = modifier.padding(
                start = padEdges.left.dp,
                top = padEdges.top.dp,
                end = padEdges.right.dp,
                bottom = padEdges.bottom.dp,
            )

            val textStyle = TextStyle(
                fontSize = sizeNum.sp,
                fontWeight = fontWeight,
                fontFamily = fontFamily,
                fontStyle = if (isItalic) FontStyle.Italic else FontStyle.Normal,
                fontFeatureSettings = if (isTabularNums) "tnum" else null,
                color = fg,
            )

            Box(
                modifier = modifier,
                contentAlignment = Alignment.Center,
            ) {
                if (iconName != null) {
                    if (rawLabelText.isEmpty()) {
                        RefinelResolvedIcon(
                            prop = iconProp,
                            fallbackName = iconName,
                            size = sizeNum.dp,
                            color = fg,
                        )
                    } else {
                        Row(
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            RefinelResolvedIcon(
                                prop = iconProp,
                                fallbackName = iconName,
                                size = sizeNum.dp,
                                color = fg,
                            )
                            BasicText(text = labelText, style = textStyle)
                        }
                    }
                } else {
                    BasicText(text = labelText, style = textStyle)
                }
            }
        }

        "text-field" -> {
            val placeholder = stringValue(props["placeholder"]) ?: ""
            val bound = props["bind"] as? ResolvedPropValue.StateBind
            val disabled = boolValue(props["disabled"]) == true
            val sizeNum = numberValue(props["size"]) ?: 16.0
            val fontWeight = RefinelTypography.fontWeight(keywordValue(props["weight"]), FontWeight.Normal)
            val fontFamily = RefinelTypography.fontFamily(props["font"])
            val fg = (colorValue(props["color"], isDark) ?: defaultForeground)
                .let { if (disabled) it.copy(alpha = it.alpha * 0.5f) else it }
            val alignKw = keywordValue(props["align"])
            val submitAction = actionValue(props["on-submit"])
            val changeAction = actionValue(props["on-change"])
            val sourceId = node.editableNodeId
            val hasSubmitTrigger = uiState.hasAnimationTrigger("submit", sourceId)

            val isItalic = boolValue(props["italic"]) == true
            val isTabularNums = boolValue(props["tabular-nums"]) == true
            val imeAction = resolveImeAction(props["ime-action"], hasSubmit = submitAction != null || hasSubmitTrigger)
            val keyboardType = resolveKeyboardType(props["keyboard-type"])
            val maxLength = resolveMaxLength(props["max-length"])

            RefinelTextFieldNode(
                nodeId = node.id,
                placeholder = placeholder,
                stateName = bound?.stateName,
                externalValue = bound?.value ?: "",
                props = props,
                isRoot = isRoot,
                isDark = isDark,
                replayKey = uiState.animationReplayToken(node),
                enabled = !disabled,
                singleLine = true,
                imeAction = imeAction,
                keyboardType = keyboardType,
                maxLength = maxLength,
                parentFlexScope = parentFlexScope,
                textStyle = TextStyle(
                    fontSize = sizeNum.sp,
                    fontWeight = fontWeight,
                    fontFamily = fontFamily,
                    fontStyle = if (isItalic) FontStyle.Italic else FontStyle.Normal,
                    fontFeatureSettings = if (isTabularNums) "tnum" else null,
                    color = fg,
                    textAlign = if (alignKw != null) RefinelTypography.textAlign(alignKw) else TextAlign.Unspecified,
                ),
                placeholderStyle = TextStyle(
                    fontSize = sizeNum.sp,
                    fontWeight = fontWeight,
                    fontFamily = fontFamily,
                    fontStyle = if (isItalic) FontStyle.Italic else FontStyle.Normal,
                    color = fg.copy(alpha = 0.5f),
                ),
                onSetState = { name, value ->
                    onSetState(name, value)
                    if (changeAction != null) {
                        onInvokeAction(changeAction.name, changeAction.args)
                    }
                },
                onSubmit = if (submitAction != null || hasSubmitTrigger) {
                    {
                        if (submitAction != null) {
                            onInvokeAction(submitAction.name, submitAction.args)
                        }
                        if (hasSubmitTrigger) {
                            onInvokeEvent("submit", sourceId)
                        }
                    }
                } else {
                    null
                },
            )
        }

        "text-area" -> {
            val placeholder = stringValue(props["placeholder"]) ?: ""
            val bound = props["bind"] as? ResolvedPropValue.StateBind
            val disabled = boolValue(props["disabled"]) == true
            val rows = (numberValue(props["rows"])?.toInt() ?: 4).coerceAtLeast(2)
            val sizeNum = numberValue(props["size"]) ?: 16.0
            val fontWeight = RefinelTypography.fontWeight(keywordValue(props["weight"]), FontWeight.Normal)
            val fontFamily = RefinelTypography.fontFamily(props["font"])
            val fg = (colorValue(props["color"], isDark) ?: defaultForeground)
                .let { if (disabled) it.copy(alpha = it.alpha * 0.5f) else it }
            val alignKw = keywordValue(props["align"])
            val changeAction = actionValue(props["on-change"])
            val isItalic = boolValue(props["italic"]) == true
            val isTabularNums = boolValue(props["tabular-nums"]) == true
            val keyboardType = resolveKeyboardType(props["keyboard-type"])
            val maxLength = resolveMaxLength(props["max-length"])

            RefinelTextFieldNode(
                nodeId = node.id,
                placeholder = placeholder,
                stateName = bound?.stateName,
                externalValue = bound?.value ?: "",
                props = props,
                isRoot = isRoot,
                isDark = isDark,
                replayKey = uiState.animationReplayToken(node),
                enabled = !disabled,
                singleLine = false,
                minLines = rows,
                minHeightDp = (rows * 22).dp,
                contentAlignment = Alignment.TopStart,
                keyboardType = keyboardType,
                maxLength = maxLength,
                parentFlexScope = parentFlexScope,
                textStyle = TextStyle(
                    fontSize = sizeNum.sp,
                    fontWeight = fontWeight,
                    fontFamily = fontFamily,
                    fontStyle = if (isItalic) FontStyle.Italic else FontStyle.Normal,
                    fontFeatureSettings = if (isTabularNums) "tnum" else null,
                    color = fg,
                    textAlign = if (alignKw != null) RefinelTypography.textAlign(alignKw) else TextAlign.Unspecified,
                ),
                placeholderStyle = TextStyle(
                    fontSize = sizeNum.sp,
                    fontWeight = fontWeight,
                    fontFamily = fontFamily,
                    fontStyle = if (isItalic) FontStyle.Italic else FontStyle.Normal,
                    color = fg.copy(alpha = 0.5f),
                ),
                onSetState = { name, value ->
                    onSetState(name, value)
                    if (changeAction != null) {
                        onInvokeAction(changeAction.name, changeAction.args)
                    }
                },
                onSubmit = null,
            )
        }

        "password-field" -> {
            val placeholder = stringValue(props["placeholder"]) ?: ""
            val bound = props["bind"] as? ResolvedPropValue.StateBind
            val disabled = boolValue(props["disabled"]) == true
            val sizeNum = numberValue(props["size"]) ?: 16.0
            val fontWeight = RefinelTypography.fontWeight(keywordValue(props["weight"]), FontWeight.Normal)
            val fontFamily = RefinelTypography.fontFamily(props["font"])
            val fg = (colorValue(props["color"], isDark) ?: defaultForeground)
                .let { if (disabled) it.copy(alpha = it.alpha * 0.5f) else it }
            val alignKw = keywordValue(props["align"])
            val submitAction = actionValue(props["on-submit"])
            val changeAction = actionValue(props["on-change"])
            val sourceId = node.editableNodeId
            val hasSubmitTrigger = uiState.hasAnimationTrigger("submit", sourceId)
            val isItalic = boolValue(props["italic"]) == true
            val isTabularNums = boolValue(props["tabular-nums"]) == true
            val imeAction = resolveImeAction(props["ime-action"], hasSubmit = submitAction != null || hasSubmitTrigger)
            val maxLength = resolveMaxLength(props["max-length"])

            RefinelTextFieldNode(
                nodeId = node.id,
                placeholder = placeholder,
                stateName = bound?.stateName,
                externalValue = bound?.value ?: "",
                props = props,
                isRoot = isRoot,
                isDark = isDark,
                replayKey = uiState.animationReplayToken(node),
                enabled = !disabled,
                singleLine = true,
                imeAction = imeAction,
                keyboardType = KeyboardType.Password,
                maxLength = maxLength,
                parentFlexScope = parentFlexScope,
                visualTransformation = PasswordVisualTransformation(),
                textStyle = TextStyle(
                    fontSize = sizeNum.sp,
                    fontWeight = fontWeight,
                    fontFamily = fontFamily,
                    fontStyle = if (isItalic) FontStyle.Italic else FontStyle.Normal,
                    fontFeatureSettings = if (isTabularNums) "tnum" else null,
                    color = fg,
                    textAlign = if (alignKw != null) RefinelTypography.textAlign(alignKw) else TextAlign.Unspecified,
                ),
                placeholderStyle = TextStyle(
                    fontSize = sizeNum.sp,
                    fontWeight = fontWeight,
                    fontFamily = fontFamily,
                    fontStyle = if (isItalic) FontStyle.Italic else FontStyle.Normal,
                    color = fg.copy(alpha = 0.5f),
                ),
                onSetState = { name, value ->
                    onSetState(name, value)
                    if (changeAction != null) {
                        onInvokeAction(changeAction.name, changeAction.args)
                    }
                },
                onSubmit = if (submitAction != null || hasSubmitTrigger) {
                    {
                        if (submitAction != null) {
                            onInvokeAction(submitAction.name, submitAction.args)
                        }
                        if (hasSubmitTrigger) {
                            onInvokeEvent("submit", sourceId)
                        }
                    }
                } else {
                    null
                },
            )
        }

        "image" -> {
            val src = when (val s = props["src"]) {
                is ResolvedPropValue.Asset -> s.path
                is ResolvedPropValue.Str -> s.value
                else -> ""
            }
            val alt = stringValue(props["alt"]) ?: ""
            val fit = when (keywordValue(props["fit"])?.lowercase()) {
                "contain" -> ContentScale.Fit
                "fill" -> ContentScale.FillBounds
                else -> ContentScale.Crop
            }
            val hasExplicitW = numberValue(props["width"]) != null ||
                percentValue(props["width"]) != null ||
                keywordValue(props["width"])?.equals("fill", ignoreCase = true) == true
            val hasExplicitH = numberValue(props["height"]) != null ||
                percentValue(props["height"]) != null ||
                keywordValue(props["height"])?.equals("fill", ignoreCase = true) == true
            val hasAspect = (numberValue(props["aspect-ratio"]) ?: 0.0) > 0.0
            var imageModifier = buildLeafModifier(
                props = props,
                isRoot = isRoot,
                isDark = isDark,
                nodeId = node.id,
                replayKey = uiState.animationReplayToken(node),
                defaultHorizontalPadding = null,
                defaultVerticalPadding = null,
                alwaysClip = true,
                parentFlexScope = parentFlexScope,
            )
            val hasFlexWidth = parentFlexScope is RefinelFlexScope.Row && resolveFlexWeight(props["flex"]) != null
            val hasFlexHeight = parentFlexScope is RefinelFlexScope.Column && resolveFlexWeight(props["flex"]) != null
            if (!isRoot && !hasExplicitW && !hasFlexWidth && !(hasAspect && hasExplicitH)) {
                imageModifier = imageModifier.width(200.dp)
            }
            if (!isRoot && !hasExplicitH && !hasFlexHeight && !hasAspect) {
                imageModifier = imageModifier.height(140.dp)
            }
            val imgSourceId = node.editableNodeId
            val imgHasTapTrigger = uiState.hasAnimationTrigger("tap", imgSourceId)
            imageModifier = imageModifier.refinelGestureClickable(
                props = props,
                onInvokeAction = onInvokeAction,
                sourceId = imgSourceId,
                hasTapTrigger = imgHasTapTrigger,
                onInvokeEvent = onInvokeEvent,
            )
            RefinelDevImage(
                src = src,
                alt = alt,
                contentScale = fit,
                assetBaseUrl = assetBaseUrl,
                modifier = imageModifier,
            )
        }

        "toggle" -> {
            val label = stringValue(props["label"]) ?: ""
            val labelChildren = richLabelChildren(node)
            val bound = props["bind"] as? ResolvedPropValue.StateBind
            val checked = bound?.value == "true"
            val disabled = boolValue(props["disabled"]) == true
            val accent = colorValue(props["accent"], isDark) ?: Color(0xFF2563EB)
            val changeAction = actionValue(props["on-change"])
            val sizeNum = numberValue(props["size"]) ?: 16.0
            val fontWeight = RefinelTypography.fontWeight(keywordValue(props["weight"]), FontWeight.Normal)
            val fontFamily = RefinelTypography.fontFamily(props["font"])
            val fg = (colorValue(props["color"], isDark) ?: defaultForeground)
                .let { if (disabled) it.copy(alpha = it.alpha * 0.5f) else it }
            val modifier = buildLeafModifier(
                props = props,
                isRoot = isRoot,
                isDark = isDark,
                nodeId = node.id,
                replayKey = uiState.animationReplayToken(node),
                defaultHorizontalPadding = null,
                defaultVerticalPadding = null,
                alwaysClip = false,
                parentFlexScope = parentFlexScope,
            )
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(10.dp),
                modifier = modifier,
            ) {
                if (labelChildren.isNotEmpty()) {
                    RefinelInlineChildren(
                        children = labelChildren,
                        rowScope = this,
                        uiState = uiState,
                        onInvokeAction = onInvokeAction,
                        onInvokeEvent = onInvokeEvent,
                        onSetState = onSetState,
                        ancestorScrollV = ancestorScrollV,
                        ancestorScrollH = ancestorScrollH,
                        assetBaseUrl = assetBaseUrl,
                    )
                } else if (label.isNotEmpty()) {
                    BasicText(
                        text = label,
                        style = TextStyle(
                            fontSize = sizeNum.sp,
                            fontWeight = fontWeight,
                            fontFamily = fontFamily,
                            color = fg,
                        ),
                    )
                }
                Switch(
                    checked = checked,
                    onCheckedChange = { next ->
                        if (bound != null) {
                            onSetState(bound.stateName, RuntimeValue.BoolVal(next))
                        }
                        if (changeAction != null) {
                            onInvokeAction(changeAction.name, changeAction.args)
                        }
                    },
                    enabled = !disabled,
                    colors = SwitchDefaults.colors(checkedTrackColor = accent),
                )
            }
        }

        "checkbox" -> {
            val label = stringValue(props["label"]) ?: ""
            val labelChildren = richLabelChildren(node)
            val bound = props["bind"] as? ResolvedPropValue.StateBind
            val checked = bound?.value == "true"
            val disabled = boolValue(props["disabled"]) == true
            val accent = colorValue(props["accent"], isDark) ?: Color(0xFF2563EB)
            val changeAction = actionValue(props["on-change"])
            val sizeNum = numberValue(props["size"]) ?: 16.0
            val fontWeight = RefinelTypography.fontWeight(keywordValue(props["weight"]), FontWeight.Normal)
            val fontFamily = RefinelTypography.fontFamily(props["font"])
            val fg = (colorValue(props["color"], isDark) ?: defaultForeground)
                .let { if (disabled) it.copy(alpha = it.alpha * 0.5f) else it }
            val modifier = buildLeafModifier(
                props = props,
                isRoot = isRoot,
                isDark = isDark,
                nodeId = node.id,
                replayKey = uiState.animationReplayToken(node),
                defaultHorizontalPadding = null,
                defaultVerticalPadding = null,
                alwaysClip = false,
                parentFlexScope = parentFlexScope,
            )
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                modifier = modifier,
            ) {
                Checkbox(
                    checked = checked,
                    onCheckedChange = { next ->
                        if (bound != null) {
                            onSetState(bound.stateName, RuntimeValue.BoolVal(next))
                        }
                        if (changeAction != null) {
                            onInvokeAction(changeAction.name, changeAction.args)
                        }
                    },
                    enabled = !disabled,
                    colors = CheckboxDefaults.colors(checkedColor = accent),
                )
                if (labelChildren.isNotEmpty()) {
                    RefinelInlineChildren(
                        children = labelChildren,
                        rowScope = this,
                        uiState = uiState,
                        onInvokeAction = onInvokeAction,
                        onInvokeEvent = onInvokeEvent,
                        onSetState = onSetState,
                        ancestorScrollV = ancestorScrollV,
                        ancestorScrollH = ancestorScrollH,
                        assetBaseUrl = assetBaseUrl,
                    )
                } else if (label.isNotEmpty()) {
                    BasicText(
                        text = label,
                        style = TextStyle(
                            fontSize = sizeNum.sp,
                            fontWeight = fontWeight,
                            fontFamily = fontFamily,
                            color = fg,
                        ),
                    )
                }
            }
        }

        "slider" -> {
            val bound = props["bind"] as? ResolvedPropValue.StateBind
            val minVal = (numberValue(props["min"]) ?: 0.0).toFloat()
            val maxVal = (numberValue(props["max"]) ?: 100.0).toFloat().coerceAtLeast(minVal + 0.001f)
            val stepVal = (numberValue(props["step"]) ?: 0.0).toFloat().coerceAtLeast(0f)
            val disabled = boolValue(props["disabled"]) == true
            val accent = colorValue(props["accent"], isDark)
            val sliderColor = colorValue(props["color"], isDark)
            val changeAction = actionValue(props["on-change"])
            val externalVal = (bound?.value?.toFloatOrNull() ?: minVal).coerceIn(minVal, maxVal)
            val isInt = isIntBoundState(uiState, bound?.stateName)
            var localVal by remember(node.id, bound?.stateName) { mutableFloatStateOf(externalVal) }
            LaunchedEffect(externalVal) {
                localVal = externalVal
            }
            val steps = computeSliderSteps(minVal, maxVal, stepVal)
            val modifier = buildLeafModifier(
                props = props,
                isRoot = isRoot,
                isDark = isDark,
                nodeId = node.id,
                replayKey = uiState.animationReplayToken(node),
                defaultHorizontalPadding = null,
                defaultVerticalPadding = null,
                alwaysClip = false,
                parentFlexScope = parentFlexScope,
            )
            Slider(
                value = localVal.coerceIn(minVal, maxVal),
                onValueChange = { raw ->
                    val snapped = snapSliderValue(raw, minVal, maxVal, stepVal)
                    localVal = snapped
                    if (bound != null) {
                        val rv = if (isInt) {
                            RuntimeValue.IntVal(round(snapped.toDouble()).toLong())
                        } else {
                            RuntimeValue.FloatVal(snapped.toDouble())
                        }
                        onSetState(bound.stateName, rv)
                    }
                    if (changeAction != null) {
                        onInvokeAction(changeAction.name, changeAction.args)
                    }
                },
                valueRange = minVal..maxVal,
                steps = steps,
                enabled = !disabled,
                colors = when {
                    accent != null && sliderColor != null -> SliderDefaults.colors(
                        thumbColor = accent,
                        activeTrackColor = accent,
                        inactiveTrackColor = sliderColor.copy(alpha = 0.24f),
                    )
                    accent != null -> SliderDefaults.colors(thumbColor = accent, activeTrackColor = accent)
                    sliderColor != null -> SliderDefaults.colors(thumbColor = sliderColor, activeTrackColor = sliderColor)
                    else -> SliderDefaults.colors()
                },
                modifier = modifier,
            )
        }

        "select" -> {
            val bound = props["bind"] as? ResolvedPropValue.StateBind
            val options = resolveOptionItems(node, props) { uiState.effectiveProps(it) }
            val placeholder = stringValue(props["placeholder"]) ?: "Select"
            val disabled = boolValue(props["disabled"]) == true
            val accent = colorValue(props["accent"], isDark)
            val changeAction = actionValue(props["on-change"])
            val sizeNum = numberValue(props["size"]) ?: 16.0
            val fontWeight = RefinelTypography.fontWeight(keywordValue(props["weight"]), FontWeight.Normal)
            val fontFamily = RefinelTypography.fontFamily(props["font"])
            val fg = (colorValue(props["color"], isDark) ?: defaultForeground)
                .let { if (disabled) it.copy(alpha = it.alpha * 0.5f) else it }
            val currentVal = bound?.value ?: ""
            val matchedOption = options.firstOrNull { it.value == currentVal }
            val matchedRichChildren = matchedOption?.node?.let { filterNonOverlayChildren(it.children) }.orEmpty()
            val displayText = resolveSelectedOptionLabel(options, currentVal, placeholder)
            var expanded by remember(node.id) { mutableStateOf(false) }
            val modifier = buildLeafModifier(
                props = props,
                isRoot = isRoot,
                isDark = isDark,
                nodeId = node.id,
                replayKey = uiState.animationReplayToken(node),
                defaultHorizontalPadding = 12.dp,
                defaultVerticalPadding = 10.dp,
                alwaysClip = true,
                parentFlexScope = parentFlexScope,
                clickableEnabled = !disabled,
                onClick = { expanded = true },
            )
            Box(
                modifier = modifier,
                contentAlignment = Alignment.CenterStart,
            ) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    val matchedIconProp = matchedOption?.props?.get("icon")
                    if (matchedRichChildren.isNotEmpty()) {
                        RefinelInlineChildren(
                            children = matchedRichChildren,
                            rowScope = this,
                            uiState = uiState,
                            onInvokeAction = onInvokeAction,
                            onInvokeEvent = onInvokeEvent,
                            onSetState = onSetState,
                            ancestorScrollV = ancestorScrollV,
                            ancestorScrollH = ancestorScrollH,
                            assetBaseUrl = assetBaseUrl,
                        )
                    } else {
                        if (matchedOption?.icon != null) {
                            RefinelResolvedIcon(
                                prop = matchedIconProp,
                                fallbackName = matchedOption.icon,
                                size = sizeNum.dp,
                                color = fg,
                            )
                        }
                        BasicText(
                            text = applyTextTransform(displayText, matchedOption?.props ?: props, props),
                            style = TextStyle(
                                fontSize = sizeNum.sp,
                                fontWeight = fontWeight,
                                fontFamily = fontFamily,
                                color = if (currentVal.isEmpty()) fg.copy(alpha = 0.5f) else fg,
                            ),
                        )
                    }
                    Icon(
                        imageVector = Icons.Rounded.ArrowDropDown,
                        contentDescription = null,
                        tint = fg,
                        modifier = Modifier.size(20.dp),
                    )
                }
                DropdownMenu(
                    expanded = expanded,
                    onDismissRequest = { expanded = false },
                ) {
                    options.forEachIndexed { idx, opt ->
                        val isSelected = opt.value == currentVal
                        val optDisabled = disabled || opt.disabled
                        val optAccent = colorValue(opt.props["accent"], isDark) ?: accent
                        val optColor = (colorValue(opt.props["color"], isDark) ?: defaultForeground)
                            .let { if (optDisabled) it.copy(alpha = it.alpha * 0.45f) else it }
                        val optSize = numberValue(opt.props["size"]) ?: sizeNum
                        val optWeight = RefinelTypography.fontWeight(
                            keywordValue(opt.props["weight"]) ?: keywordValue(props["weight"]),
                            if (isSelected) FontWeight.SemiBold else fontWeight,
                        )
                        val optFont = RefinelTypography.fontFamily(opt.props["font"] ?: props["font"])
                        val richChildren = opt.node?.let { filterNonOverlayChildren(it.children) }.orEmpty()
                        key("${opt.id}:$idx") {
                            DropdownMenuItem(
                                enabled = !optDisabled,
                                leadingIcon = opt.icon?.let { iconName ->
                                    {
                                        RefinelResolvedIcon(
                                            prop = opt.props["icon"],
                                            fallbackName = iconName,
                                            size = optSize.dp,
                                            color = if (isSelected && optAccent != null) optAccent else optColor,
                                        )
                                    }
                                },
                                text = {
                                    if (richChildren.isNotEmpty()) {
                                        Row(
                                            verticalAlignment = Alignment.CenterVertically,
                                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                                        ) {
                                            richChildren.forEach { child ->
                                                key(child.id) {
                                                    RefinelNodeRendererImpl(
                                                        node = child,
                                                        uiState = uiState,
                                                        isRoot = false,
                                                        onInvokeAction = onInvokeAction,
                                                        onInvokeEvent = onInvokeEvent,
                                                        onSetState = onSetState,
                                                        ancestorScrollV = ancestorScrollV,
                                                        ancestorScrollH = ancestorScrollH,
                                                        assetBaseUrl = assetBaseUrl,
                                                        parentFlexScope = RefinelFlexScope.Row(this),
                                                    )
                                                }
                                            }
                                        }
                                    } else {
                                        BasicText(
                                            text = applyTextTransform(opt.label.ifEmpty { opt.value }, opt.props, props),
                                            style = TextStyle(
                                                fontSize = optSize.sp,
                                                fontWeight = optWeight,
                                                fontFamily = optFont,
                                                color = if (isSelected && optAccent != null && !optDisabled) optAccent else optColor,
                                            ),
                                        )
                                    }
                                },
                                onClick = {
                                    if (!optDisabled) {
                                        expanded = false
                                        if (bound != null) {
                                            onSetState(bound.stateName, RuntimeValue.StringVal(opt.value))
                                        }
                                        if (changeAction != null) {
                                            onInvokeAction(changeAction.name, changeAction.args)
                                        }
                                    }
                                },
                                modifier = if (opt.node != null) Modifier.testTag(opt.id) else Modifier,
                            )
                        }
                    }
                }
            }
        }

        "date-picker" -> {
            RefinelDatePickerNode(
                nodeId = node.id,
                props = props,
                isRoot = isRoot,
                isDark = isDark,
                defaultForeground = defaultForeground,
                replayKey = uiState.animationReplayToken(node),
                onSetState = onSetState,
                onInvokeAction = onInvokeAction,
                parentFlexScope = parentFlexScope,
            )
        }

        "spinner" -> {
            val sizeDp = (numberValue(props["size"]) ?: 24.0).dp
            val tint = colorValue(props["color"], isDark) ?: Color(0xFF2563EB)
            val modifier = buildLeafModifier(
                props = props,
                isRoot = isRoot,
                isDark = isDark,
                nodeId = node.id,
                replayKey = uiState.animationReplayToken(node),
                defaultHorizontalPadding = null,
                defaultVerticalPadding = null,
                alwaysClip = false,
                parentFlexScope = parentFlexScope,
            )
            CircularProgressIndicator(
                color = tint,
                strokeWidth = 2.5.dp,
                modifier = modifier.size(sizeDp),
            )
        }

        "progress" -> {
            // `progress` intentionally does NOT support `:bg` track color override.
            val progressProps = props.filterKeys { it != "bg" }
            val valueNum = numberValue(props["value"])
            val maxNum = (numberValue(props["max"]) ?: 1.0).coerceAtLeast(0.0001)
            val tint = colorValue(props["color"], isDark) ?: Color(0xFF2563EB)
            val modifier = buildLeafModifier(
                props = progressProps,
                isRoot = isRoot,
                isDark = isDark,
                nodeId = node.id,
                replayKey = uiState.animationReplayToken(node),
                defaultHorizontalPadding = null,
                defaultVerticalPadding = null,
                alwaysClip = false,
                parentFlexScope = parentFlexScope,
            )
            Box(modifier = modifier) {
                if (valueNum != null) {
                    val fraction = (valueNum / maxNum).coerceIn(0.0, 1.0).toFloat()
                    LinearProgressIndicator(
                        progress = { fraction },
                        color = tint,
                    )
                } else {
                    LinearProgressIndicator(color = tint)
                }
            }
        }

        "segmented" -> {
            val bound = props["bind"] as? ResolvedPropValue.StateBind
            val options = resolveOptionItems(node, props) { uiState.effectiveProps(it) }
            val currentVal = bound?.value ?: ""
            val disabled = boolValue(props["disabled"]) == true
            val accent = colorValue(props["accent"], isDark)
            val fg = colorValue(props["color"], isDark) ?: defaultForeground
            val sizeNum = numberValue(props["size"]) ?: 14.0
            val fontWeight = RefinelTypography.fontWeight(keywordValue(props["weight"]), FontWeight.Normal)
            val fontFamily = RefinelTypography.fontFamily(props["font"])
            val changeAction = actionValue(props["on-change"])
            val modifier = buildLeafModifier(
                props = props,
                isRoot = isRoot,
                isDark = isDark,
                nodeId = node.id,
                replayKey = uiState.animationReplayToken(node),
                defaultHorizontalPadding = null,
                defaultVerticalPadding = null,
                alwaysClip = false,
                parentFlexScope = parentFlexScope,
            )
            if (options.isNotEmpty()) {
                SingleChoiceSegmentedButtonRow(modifier = modifier) {
                    options.forEachIndexed { idx, opt ->
                        val isSelected = currentVal == opt.value
                        val optDisabled = disabled || opt.disabled
                        val optAccent = colorValue(opt.props["accent"], isDark) ?: accent
                        val optColor = (colorValue(opt.props["color"], isDark) ?: fg)
                            .let { if (optDisabled) it.copy(alpha = it.alpha * 0.5f) else it }
                        val optSize = numberValue(opt.props["size"]) ?: sizeNum
                        val optWeight = RefinelTypography.fontWeight(
                            keywordValue(opt.props["weight"]) ?: keywordValue(props["weight"]),
                            if (isSelected) FontWeight.SemiBold else fontWeight,
                        )
                        val optFont = RefinelTypography.fontFamily(opt.props["font"] ?: props["font"])
                        val richChildren = opt.node?.let { filterNonOverlayChildren(it.children) }.orEmpty()
                        SegmentedButton(
                            selected = isSelected,
                            onClick = {
                                if (!optDisabled) {
                                    if (bound != null) {
                                        onSetState(bound.stateName, RuntimeValue.StringVal(opt.value))
                                    }
                                    if (changeAction != null) {
                                        onInvokeAction(changeAction.name, changeAction.args)
                                    }
                                }
                            },
                            enabled = !optDisabled,
                            shape = SegmentedButtonDefaults.itemShape(index = idx, count = options.size),
                            colors = if (optAccent != null) {
                                SegmentedButtonDefaults.colors(
                                    activeContainerColor = optAccent.copy(alpha = 0.18f),
                                    activeContentColor = optAccent,
                                )
                            } else {
                                SegmentedButtonDefaults.colors()
                            },
                            icon = {
                                if (opt.icon != null) {
                                    RefinelResolvedIcon(
                                        prop = opt.props["icon"],
                                        fallbackName = opt.icon,
                                        size = SegmentedButtonDefaults.IconSize,
                                        color = if (isSelected && optAccent != null && !optDisabled) optAccent else optColor,
                                    )
                                } else if (richChildren.isEmpty()) {
                                    SegmentedButtonDefaults.Icon(active = isSelected)
                                }
                            },
                            modifier = if (opt.node != null) Modifier.testTag(opt.id) else Modifier,
                        ) {
                            if (richChildren.isNotEmpty()) {
                                Row(
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                                ) {
                                    richChildren.forEach { child ->
                                        key(child.id) {
                                            RefinelNodeRendererImpl(
                                                node = child,
                                                uiState = uiState,
                                                isRoot = false,
                                                onInvokeAction = onInvokeAction,
                                                onInvokeEvent = onInvokeEvent,
                                                onSetState = onSetState,
                                                ancestorScrollV = ancestorScrollV,
                                                ancestorScrollH = ancestorScrollH,
                                                assetBaseUrl = assetBaseUrl,
                                                parentFlexScope = RefinelFlexScope.Row(this),
                                            )
                                        }
                                    }
                                }
                            } else {
                                BasicText(
                                    text = applyTextTransform(opt.label.ifEmpty { opt.value }, opt.props, props),
                                    style = TextStyle(
                                        fontSize = optSize.sp,
                                        fontWeight = optWeight,
                                        fontFamily = optFont,
                                        color = if (isSelected && optAccent != null && !optDisabled) optAccent else optColor,
                                    ),
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                            }
                        }
                    }
                }
            }
        }

        "stepper" -> {
            val bound = props["bind"] as? ResolvedPropValue.StateBind
            val label = stringValue(props["label"]) ?: ""
            val labelChildren = richLabelChildren(node)
            val minVal = numberValue(props["min"]) ?: 0.0
            val maxVal = (numberValue(props["max"]) ?: 100.0).coerceAtLeast(minVal)
            val stepVal = (numberValue(props["step"]) ?: 1.0).coerceAtLeast(0.0001)
            val disabled = boolValue(props["disabled"]) == true
            val accent = colorValue(props["accent"], isDark) ?: Color(0xFF2563EB)
            val fg = (colorValue(props["color"], isDark) ?: defaultForeground)
                .let { if (disabled) it.copy(alpha = it.alpha * 0.5f) else it }
            val changeAction = actionValue(props["on-change"])
            val isInt = isIntBoundState(uiState, bound?.stateName)
            val curVal = (bound?.value?.toDoubleOrNull() ?: minVal).coerceIn(minVal, maxVal)
            val displayVal = formatStepperDisplayValue(curVal, isInt)
            val modifier = buildLeafModifier(
                props = props,
                isRoot = isRoot,
                isDark = isDark,
                nodeId = node.id,
                replayKey = uiState.animationReplayToken(node),
                defaultHorizontalPadding = null,
                defaultVerticalPadding = null,
                alwaysClip = false,
                parentFlexScope = parentFlexScope,
            )
            val canDecrement = !disabled && curVal > minVal + 1e-9
            val canIncrement = !disabled && curVal < maxVal - 1e-9
            fun applyDelta(delta: Double) {
                val nextVal = stepClampedValue(curVal, delta, minVal, maxVal)
                if (bound != null) {
                    val rv = if (isInt) {
                        RuntimeValue.IntVal(round(nextVal).toLong())
                    } else {
                        RuntimeValue.FloatVal(nextVal)
                    }
                    onSetState(bound.stateName, rv)
                }
                if (changeAction != null) {
                    onInvokeAction(changeAction.name, changeAction.args)
                }
            }
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(10.dp),
                modifier = modifier,
            ) {
                if (labelChildren.isNotEmpty()) {
                    RefinelInlineChildren(
                        children = labelChildren,
                        rowScope = this,
                        uiState = uiState,
                        onInvokeAction = onInvokeAction,
                        onInvokeEvent = onInvokeEvent,
                        onSetState = onSetState,
                        ancestorScrollV = ancestorScrollV,
                        ancestorScrollH = ancestorScrollH,
                        assetBaseUrl = assetBaseUrl,
                    )
                } else if (label.isNotEmpty()) {
                    BasicText(
                        text = label,
                        style = TextStyle(fontSize = 15.sp, fontWeight = FontWeight.Medium, color = fg),
                    )
                }
                Box(
                    modifier = Modifier
                        .size(32.dp)
                        .clip(RoundedCornerShape(8.dp))
                        .background(accent.copy(alpha = if (canDecrement) 0.14f else 0.06f))
                        .clickable(enabled = canDecrement) { applyDelta(-stepVal) },
                    contentAlignment = Alignment.Center,
                ) {
                    BasicText(
                        text = "−",
                        style = TextStyle(
                            fontSize = 18.sp,
                            fontWeight = FontWeight.SemiBold,
                            color = if (canDecrement) accent else fg.copy(alpha = 0.35f),
                        ),
                    )
                }
                BasicText(
                    text = displayVal,
                    style = TextStyle(
                        fontSize = 15.sp,
                        fontWeight = FontWeight.SemiBold,
                        fontFeatureSettings = "tnum",
                        color = fg,
                    ),
                )
                Box(
                    modifier = Modifier
                        .size(32.dp)
                        .clip(RoundedCornerShape(8.dp))
                        .background(accent.copy(alpha = if (canIncrement) 0.14f else 0.06f))
                        .clickable(enabled = canIncrement) { applyDelta(stepVal) },
                    contentAlignment = Alignment.Center,
                ) {
                    BasicText(
                        text = "+",
                        style = TextStyle(
                            fontSize = 18.sp,
                            fontWeight = FontWeight.SemiBold,
                            color = if (canIncrement) accent else fg.copy(alpha = 0.35f),
                        ),
                    )
                }
            }
        }

        "link" -> {
            val url = stringValue(props["url"]) ?: ""
            val rawLabelText = stringValue(props["label"]) ?: ""
            val labelText = applyTextTransform(rawLabelText, props)
            val labelChildren = richLabelChildren(node)
            val iconProp = props["icon"]
            val iconName = iconValue(iconProp)
            val disabled = boolValue(props["disabled"]) == true
            val sizeNum = numberValue(props["size"]) ?: 16.0
            val fontWeight = RefinelTypography.fontWeight(keywordValue(props["weight"]), FontWeight.Medium)
            val fontFamily = RefinelTypography.fontFamily(props["font"])
            val isItalic = boolValue(props["italic"]) == true
            val isTabularNums = boolValue(props["tabular-nums"]) == true
            val underline = boolValue(props["underline"]) ?: true
            val transitionSpec = resolveTransitionSpec(props)
            val fg = animateRefinelColor(
                (colorValue(props["color"], isDark) ?: Color(0xFF2563EB))
                    .let { if (disabled) it.copy(alpha = it.alpha * 0.5f) else it },
                transitionSpec,
                "color",
            )
            val uriHandler = LocalUriHandler.current
            val canOpen = !disabled && isAllowedExternalUrl(url)
            val modifier = buildLeafModifier(
                props = props,
                isRoot = isRoot,
                isDark = isDark,
                nodeId = node.id,
                replayKey = uiState.animationReplayToken(node),
                defaultHorizontalPadding = null,
                defaultVerticalPadding = null,
                alwaysClip = false,
                parentFlexScope = parentFlexScope,
            ).clickable(enabled = canOpen) {
                runCatching { uriHandler.openUri(url.trim()) }
            }
            val textStyle = TextStyle(
                fontSize = sizeNum.sp,
                fontWeight = fontWeight,
                fontFamily = fontFamily,
                fontStyle = if (isItalic) FontStyle.Italic else FontStyle.Normal,
                fontFeatureSettings = if (isTabularNums) "tnum" else null,
                textDecoration = if (underline) TextDecoration.Underline else TextDecoration.None,
                color = fg,
            )
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
                modifier = modifier,
            ) {
                if (labelChildren.isNotEmpty()) {
                    RefinelInlineChildren(
                        children = labelChildren,
                        rowScope = this,
                        uiState = uiState,
                        onInvokeAction = onInvokeAction,
                        onInvokeEvent = onInvokeEvent,
                        onSetState = onSetState,
                        ancestorScrollV = ancestorScrollV,
                        ancestorScrollH = ancestorScrollH,
                        assetBaseUrl = assetBaseUrl,
                    )
                } else {
                    if (iconName != null) {
                        RefinelResolvedIcon(
                            prop = iconProp,
                            fallbackName = iconName,
                            size = sizeNum.dp,
                            color = fg,
                        )
                    }
                    if (labelText.isNotEmpty()) {
                        BasicText(text = labelText, style = textStyle)
                    }
                }
            }
        }

        "grid" -> {
            val anchor = alignAnchor(keywordValue(props["align"]))
            val baseGap = numberValue(props["gap"]) ?: 0.0
            val colGap = (numberValue(props["column-gap"]) ?: baseGap).dp
            val rowGap = (numberValue(props["row-gap"]) ?: baseGap).dp
            val cols = (numberValue(props["columns"])?.let { kotlin.math.round(it).toInt() } ?: 2).coerceAtLeast(1)
            val scrollAxis = resolveScrollAxis(props["scroll"])
            val scrollsVertically = scrollAxis in setOf("vertical", "y", "both", "xy")
            val refreshAction = if (scrollsVertically) actionValue(props["on-refresh"]) else null
            val childScrollV = ancestorScrollV || scrollsVertically
            val childScrollH = ancestorScrollH || scrollAxis in setOf("horizontal", "x", "both", "xy")
            val defaultFillWidth = !(parentFlexScope is RefinelFlexScope.Row && resolveFlexWeight(props["flex"]) != null)
            val flatChildren = flattenGridChildren(node.children)
            val contentBody: @Composable (Modifier) -> Unit = { gridMod ->
                RefinelDevGrid(
                    columns = cols,
                    columnGap = colGap,
                    rowGap = rowGap,
                    horizontalAlignment = anchor.horizontal,
                    verticalAlignment = anchor.vertical,
                    modifier = gridMod,
                ) {
                    flatChildren.forEach { child ->
                        key(child.id) {
                            RefinelNodeRendererImpl(
                                node = child,
                                uiState = uiState,
                                isRoot = false,
                                onInvokeAction = onInvokeAction,
                                onInvokeEvent = onInvokeEvent,
                                onSetState = onSetState,
                                ancestorScrollV = childScrollV,
                                ancestorScrollH = childScrollH,
                                assetBaseUrl = assetBaseUrl,
                                parentFlexScope = null,
                            )
                        }
                    }
                }
            }
            WithLayoutDirection(props["layout-direction"]) {
                if (refreshAction != null) {
                    val outerMod = buildPullToRefreshOuterModifier(
                        props = props,
                        isRoot = isRoot,
                        replayKey = uiState.animationReplayToken(node),
                        parentFlexScope = parentFlexScope,
                        defaultFillWidth = defaultFillWidth,
                    )
                    val innerMod = buildContainerModifier(
                        props = props,
                        isRoot = isRoot,
                        isDark = isDark,
                        nodeId = node.id,
                        replayKey = uiState.animationReplayToken(node),
                        onInvokeAction = onInvokeAction,
                        defaultFillWidth = defaultFillWidth,
                        parentFlexScope = null,
                        applyOuterLayout = false,
                        fillParentInPullRefresh = isRoot ||
                            hasExplicitHeight(props) ||
                            (parentFlexScope is RefinelFlexScope.Column && resolveFlexWeight(props["flex"]) != null),
                        sourceId = node.editableNodeId,
                        hasTapTrigger = uiState.hasAnimationTrigger("tap", node.editableNodeId),
                        onInvokeEvent = onInvokeEvent,
                    )
                    RefinelPullToRefreshHost(
                        nodeId = node.id,
                        refreshAction = refreshAction,
                        outerModifier = outerMod,
                        onInvokeAction = onInvokeAction,
                    ) {
                        contentBody(innerMod)
                    }
                } else {
                    val modifier = buildContainerModifier(
                        props = props,
                        isRoot = isRoot,
                        isDark = isDark,
                        nodeId = node.id,
                        replayKey = uiState.animationReplayToken(node),
                        onInvokeAction = onInvokeAction,
                        defaultFillWidth = defaultFillWidth,
                        parentFlexScope = parentFlexScope,
                        sourceId = node.editableNodeId,
                        hasTapTrigger = uiState.hasAnimationTrigger("tap", node.editableNodeId),
                        onInvokeEvent = onInvokeEvent,
                    )
                    contentBody(modifier)
                }
            }
        }

        "tabs" -> {
            val tabNodes = node.children.filter { it.kind == "tab" }
            val bound = props["bind"] as? ResolvedPropValue.StateBind
            val boundValue = bound?.value ?: ""
            val isBottom = resolveTabsPosition(props["position"]) == "bottom"
            val changeAction = actionValue(props["on-change"])
            val accent = colorValue(props["accent"], isDark) ?: Color(0xFF2563EB)
            val fg = colorValue(props["color"], isDark) ?: defaultForeground
            val sizeNum = numberValue(props["size"])
            val fontWeight = RefinelTypography.fontWeight(keywordValue(props["weight"]), FontWeight.Medium)
            val hairlineColor = fg.copy(alpha = 0.12f)
            val rawActiveIdx = resolveActiveTabIndex(tabNodes, boundValue) { uiState.effectiveProps(it) }
            val safeActiveIdx = clampTabIndex(rawActiveIdx, tabNodes.size)
            val activeTab = if (safeActiveIdx in tabNodes.indices) tabNodes[safeActiveIdx] else null
            val defaultFillWidth = !(parentFlexScope is RefinelFlexScope.Row && resolveFlexWeight(props["flex"]) != null)

            WithLayoutDirection(props["layout-direction"]) {
                val containerModifier = buildContainerModifier(
                    props = props,
                    isRoot = isRoot,
                    isDark = isDark,
                    nodeId = node.id,
                    replayKey = uiState.animationReplayToken(node),
                    onInvokeAction = onInvokeAction,
                    defaultFillWidth = defaultFillWidth,
                    applyScroll = false,
                    parentFlexScope = parentFlexScope,
                )
                Column(modifier = containerModifier) {
                    if (!isBottom) {
                        if (tabNodes.isNotEmpty()) {
                            val activeTabProps = uiState.effectiveProps(tabNodes[safeActiveIdx])
                            val activeAccent = colorValue(activeTabProps["accent"], isDark) ?: accent
                            TabRow(
                                selectedTabIndex = safeActiveIdx,
                                modifier = Modifier.fillMaxWidth(),
                                containerColor = Color.Transparent,
                                contentColor = fg,
                                indicator = { tabPositions ->
                                    if (safeActiveIdx in tabPositions.indices) {
                                        TabRowDefaults.SecondaryIndicator(
                                            modifier = Modifier.tabIndicatorOffset(tabPositions[safeActiveIdx]),
                                            color = activeAccent,
                                        )
                                    }
                                },
                                divider = {
                                    Box(
                                        modifier = Modifier
                                            .fillMaxWidth()
                                            .height(1.dp)
                                            .background(hairlineColor),
                                    )
                                },
                            ) {
                                tabNodes.forEachIndexed { idx, tabNode ->
                                    key(tabNode.id) {
                                        val tabProps = uiState.effectiveProps(tabNode)
                                        val tabValue = stringValue(tabProps["value"]) ?: ""
                                        val tabLabel = stringValue(tabProps["label"]) ?: tabValue
                                        val tabIcon = iconValue(tabProps["icon"])
                                        val tabDisabled = boolValue(tabProps["disabled"]) == true
                                        val isActive = idx == safeActiveIdx
                                        val tabAccent = colorValue(tabProps["accent"], isDark) ?: accent
                                        val tabColor = colorValue(tabProps["color"], isDark) ?: fg
                                        val tabSize = numberValue(tabProps["size"]) ?: sizeNum ?: 14.0
                                        val tabWeight = RefinelTypography.fontWeight(
                                            keywordValue(tabProps["weight"]) ?: keywordValue(props["weight"]),
                                            if (isActive) FontWeight.SemiBold else fontWeight,
                                        )
                                        val tabFont = RefinelTypography.fontFamily(tabProps["font"] ?: props["font"])
                                        val tint = when {
                                            tabDisabled -> tabColor.copy(alpha = 0.35f)
                                            isActive -> tabAccent
                                            else -> tabColor.copy(alpha = 0.65f)
                                        }
                                        Tab(
                                            selected = isActive,
                                            onClick = {
                                                if (!tabDisabled) {
                                                    if (bound != null) {
                                                        onSetState(bound.stateName, RuntimeValue.StringVal(tabValue))
                                                    }
                                                    if (changeAction != null) {
                                                        onInvokeAction(changeAction.name, changeAction.args)
                                                    }
                                                }
                                            },
                                            enabled = !tabDisabled,
                                            selectedContentColor = tabAccent,
                                            unselectedContentColor = tabColor.copy(alpha = 0.65f),
                                            modifier = Modifier.testTag(tabNode.id),
                                            text = {
                                                Row(
                                                    verticalAlignment = Alignment.CenterVertically,
                                                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                                                ) {
                                                    if (tabIcon != null) {
                                                        RefinelResolvedIcon(
                                                            prop = tabProps["icon"],
                                                            fallbackName = tabIcon,
                                                            size = 16.dp,
                                                            color = tint,
                                                        )
                                                    }
                                                    BasicText(
                                                        text = applyTextTransform(tabLabel, tabProps),
                                                        style = TextStyle(
                                                            fontSize = tabSize.sp,
                                                            fontWeight = tabWeight,
                                                            fontFamily = tabFont,
                                                            color = tint,
                                                        ),
                                                        maxLines = 1,
                                                        overflow = TextOverflow.Ellipsis,
                                                    )
                                                }
                                            },
                                        )
                                    }
                                }
                            }
                        }
                        if (activeTab != null) {
                            val bodyChildren = filterNonOverlayChildren(activeTab.children)
                            Column(modifier = Modifier.fillMaxWidth()) {
                                bodyChildren.forEach { child ->
                                    key(child.id) {
                                        RefinelNodeRendererImpl(
                                            node = child,
                                            uiState = uiState,
                                            isRoot = false,
                                            onInvokeAction = onInvokeAction,
                                            onInvokeEvent = onInvokeEvent,
                                            onSetState = onSetState,
                                            ancestorScrollV = ancestorScrollV,
                                            ancestorScrollH = ancestorScrollH,
                                            assetBaseUrl = assetBaseUrl,
                                            parentFlexScope = RefinelFlexScope.Column(this),
                                        )
                                    }
                                }
                            }
                        }
                    } else {
                        Box(
                            modifier = Modifier
                                .weight(1f)
                                .fillMaxWidth(),
                            contentAlignment = Alignment.TopStart,
                        ) {
                            if (activeTab != null) {
                                val bodyChildren = filterNonOverlayChildren(activeTab.children)
                                Column(modifier = Modifier.fillMaxWidth()) {
                                    bodyChildren.forEach { child ->
                                        key(child.id) {
                                            RefinelNodeRendererImpl(
                                                node = child,
                                                uiState = uiState,
                                                isRoot = false,
                                                onInvokeAction = onInvokeAction,
                                                onInvokeEvent = onInvokeEvent,
                                                onSetState = onSetState,
                                                ancestorScrollV = ancestorScrollV,
                                                ancestorScrollH = ancestorScrollH,
                                                assetBaseUrl = assetBaseUrl,
                                                parentFlexScope = RefinelFlexScope.Column(this),
                                            )
                                        }
                                    }
                                }
                            }
                        }
                        if (tabNodes.isNotEmpty()) {
                            NavigationBar(
                                modifier = Modifier.fillMaxWidth(),
                                containerColor = colorValue(props["bg"], isDark) ?: neutralSurfaceColor(isDark),
                                contentColor = fg,
                            ) {
                                tabNodes.forEachIndexed { idx, tabNode ->
                                    key(tabNode.id) {
                                        val tabProps = uiState.effectiveProps(tabNode)
                                        val tabValue = stringValue(tabProps["value"]) ?: ""
                                        val tabLabel = stringValue(tabProps["label"]) ?: tabValue
                                        val tabIcon = iconValue(tabProps["icon"])
                                        val tabDisabled = boolValue(tabProps["disabled"]) == true
                                        val isActive = idx == safeActiveIdx
                                        val tabAccent = colorValue(tabProps["accent"], isDark) ?: accent
                                        val tabColor = colorValue(tabProps["color"], isDark) ?: fg
                                        val tabSize = numberValue(tabProps["size"]) ?: sizeNum ?: 11.0
                                        val tabWeight = RefinelTypography.fontWeight(
                                            keywordValue(tabProps["weight"]) ?: keywordValue(props["weight"]),
                                            if (isActive) FontWeight.SemiBold else fontWeight,
                                        )
                                        val tabFont = RefinelTypography.fontFamily(tabProps["font"] ?: props["font"])
                                        val tint = when {
                                            tabDisabled -> tabColor.copy(alpha = 0.35f)
                                            isActive -> tabAccent
                                            else -> tabColor.copy(alpha = 0.65f)
                                        }
                                        NavigationBarItem(
                                            selected = isActive,
                                            onClick = {
                                                if (!tabDisabled) {
                                                    if (bound != null) {
                                                        onSetState(bound.stateName, RuntimeValue.StringVal(tabValue))
                                                    }
                                                    if (changeAction != null) {
                                                        onInvokeAction(changeAction.name, changeAction.args)
                                                    }
                                                }
                                            },
                                            enabled = !tabDisabled,
                                            modifier = Modifier.testTag(tabNode.id),
                                            colors = NavigationBarItemDefaults.colors(
                                                selectedIconColor = tabAccent,
                                                selectedTextColor = tabAccent,
                                                indicatorColor = tabAccent.copy(alpha = 0.16f),
                                                unselectedIconColor = tabColor.copy(alpha = 0.65f),
                                                unselectedTextColor = tabColor.copy(alpha = 0.65f),
                                                disabledIconColor = tabColor.copy(alpha = 0.35f),
                                                disabledTextColor = tabColor.copy(alpha = 0.35f),
                                            ),
                                            icon = {
                                                if (tabIcon != null) {
                                                    RefinelResolvedIcon(
                                                        prop = tabProps["icon"],
                                                        fallbackName = tabIcon,
                                                        size = 20.dp,
                                                        color = tint,
                                                    )
                                                }
                                            },
                                            label = {
                                                BasicText(
                                                    text = applyTextTransform(tabLabel, tabProps),
                                                    style = TextStyle(
                                                        fontSize = tabSize.sp,
                                                        fontWeight = tabWeight,
                                                        fontFamily = tabFont,
                                                        color = tint,
                                                    ),
                                                    maxLines = 1,
                                                    overflow = TextOverflow.Ellipsis,
                                                )
                                            },
                                        )
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        "tab", "option", "disclosure-header" -> Unit

        "radio-group" -> {
            val bound = props["bind"] as? ResolvedPropValue.StateBind
            val options = resolveOptionItems(node, props) { uiState.effectiveProps(it) }
            val currentVal = bound?.value ?: ""
            val isHorizontal = keywordValue(props["direction"])?.lowercase() == "horizontal"
            val gap = (numberValue(props["gap"]) ?: 8.0).dp
            val disabled = boolValue(props["disabled"]) == true
            val accent = colorValue(props["accent"], isDark) ?: Color(0xFF2563EB)
            val fg = colorValue(props["color"], isDark) ?: defaultForeground
            val sizeNum = numberValue(props["size"]) ?: 15.0
            val fontWeight = RefinelTypography.fontWeight(keywordValue(props["weight"]), FontWeight.Normal)
            val fontFamily = RefinelTypography.fontFamily(props["font"])
            val changeAction = actionValue(props["on-change"])
            val modifier = buildLeafModifier(
                props = props,
                isRoot = isRoot,
                isDark = isDark,
                nodeId = node.id,
                replayKey = uiState.animationReplayToken(node),
                defaultHorizontalPadding = null,
                defaultVerticalPadding = null,
                alwaysClip = false,
                parentFlexScope = parentFlexScope,
            ).selectableGroup()
            val renderOption: @Composable (Int, RefinelOptionItem) -> Unit = { idx, opt ->
                val isSelected = opt.value == currentVal
                val optDisabled = disabled || opt.disabled
                val optAccent = colorValue(opt.props["accent"], isDark) ?: accent
                val optColor = (colorValue(opt.props["color"], isDark) ?: fg)
                    .let { if (optDisabled) it.copy(alpha = it.alpha * 0.5f) else it }
                val optSize = numberValue(opt.props["size"]) ?: sizeNum
                val optWeight = RefinelTypography.fontWeight(
                    keywordValue(opt.props["weight"]) ?: keywordValue(props["weight"]),
                    fontWeight,
                )
                val optFont = RefinelTypography.fontFamily(opt.props["font"] ?: props["font"])
                val richChildren = opt.node?.let { filterNonOverlayChildren(it.children) }.orEmpty()
                key("${opt.id}:$idx") {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        modifier = Modifier
                            .selectable(
                                selected = isSelected,
                                enabled = !optDisabled,
                                role = Role.RadioButton,
                                onClick = {
                                    if (bound != null) {
                                        onSetState(bound.stateName, RuntimeValue.StringVal(opt.value))
                                    }
                                    if (changeAction != null) {
                                        onInvokeAction(changeAction.name, changeAction.args)
                                    }
                                },
                            )
                            .then(if (opt.node != null) Modifier.testTag(opt.id) else Modifier),
                    ) {
                        RadioButton(
                            selected = isSelected,
                            onClick = null,
                            enabled = !optDisabled,
                            colors = RadioButtonDefaults.colors(
                                selectedColor = optAccent,
                                unselectedColor = optColor.copy(alpha = 0.6f),
                                disabledSelectedColor = optAccent.copy(alpha = 0.38f),
                                disabledUnselectedColor = optColor.copy(alpha = 0.38f),
                            ),
                        )
                        if (richChildren.isNotEmpty()) {
                            Row(
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(6.dp),
                            ) {
                                richChildren.forEach { child ->
                                    key(child.id) {
                                        RefinelNodeRendererImpl(
                                            node = child,
                                            uiState = uiState,
                                            isRoot = false,
                                            onInvokeAction = onInvokeAction,
                                            onInvokeEvent = onInvokeEvent,
                                            onSetState = onSetState,
                                            ancestorScrollV = ancestorScrollV,
                                            ancestorScrollH = ancestorScrollH,
                                            assetBaseUrl = assetBaseUrl,
                                            parentFlexScope = RefinelFlexScope.Row(this),
                                        )
                                    }
                                }
                            }
                        } else {
                            if (opt.icon != null) {
                                RefinelResolvedIcon(
                                    prop = opt.props["icon"],
                                    fallbackName = opt.icon,
                                    size = optSize.dp,
                                    color = if (isSelected && !optDisabled) optAccent else optColor,
                                )
                            }
                            if (opt.label.isNotEmpty()) {
                                BasicText(
                                    text = applyTextTransform(opt.label, opt.props, props),
                                    style = TextStyle(
                                        fontSize = optSize.sp,
                                        fontWeight = optWeight,
                                        fontFamily = optFont,
                                        color = optColor,
                                    ),
                                )
                            }
                        }
                    }
                }
            }
            if (isHorizontal) {
                Row(
                    modifier = modifier,
                    horizontalArrangement = Arrangement.spacedBy(gap),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    options.forEachIndexed { idx, opt -> renderOption(idx, opt) }
                }
            } else {
                Column(
                    modifier = modifier,
                    verticalArrangement = Arrangement.spacedBy(gap),
                ) {
                    options.forEachIndexed { idx, opt -> renderOption(idx, opt) }
                }
            }
        }

        "disclosure" -> {
            val bound = props["bind"] as? ResolvedPropValue.StateBind
            val expanded = bound?.value == "true"
            val label = stringValue(props["label"]) ?: ""
            val iconName = iconValue(props["icon"])
            val disabled = boolValue(props["disabled"]) == true
            val gap = (numberValue(props["gap"]) ?: 8.0).dp
            val accent = colorValue(props["accent"], isDark)
            val fg = (colorValue(props["color"], isDark) ?: defaultForeground)
                .let { if (disabled) it.copy(alpha = it.alpha * 0.5f) else it }
            val chevronTint = (accent ?: fg).let { if (disabled) it.copy(alpha = it.alpha * 0.5f) else it }
            val sizeNum = numberValue(props["size"]) ?: 16.0
            val fontWeight = RefinelTypography.fontWeight(keywordValue(props["weight"]), FontWeight.Medium)
            val fontFamily = RefinelTypography.fontFamily(props["font"])
            val changeAction = actionValue(props["on-change"])
            val parts = splitDisclosureParts(node.children)
            val headerNode = parts.header
            val headerProps = headerNode?.let { uiState.effectiveProps(it) }
            val headerChildren = headerNode?.let { filterNonOverlayChildren(it.children) }.orEmpty()
            val visibleChildren = parts.bodyChildren
            val headerBg = headerProps?.let { colorValue(it["bg"], isDark) }
            val headerRadius = headerProps?.let { numberValue(it["radius"]) }?.coerceAtLeast(0.0)?.dp
            val headerPad = headerProps?.let { resolvedPaddingEdges(it) }
            val headerGap = (headerProps?.let { numberValue(it["gap"]) } ?: 8.0).dp
            val headerAlignAnchor = alignAnchor(headerProps?.let { keywordValue(it["align"]) })
            val headerVerticalAlign = when (headerAlignAnchor.vertical) {
                0 -> Alignment.Top
                2 -> Alignment.Bottom
                else -> Alignment.CenterVertically
            }
            val headerChevronTint = headerProps?.let { colorValue(it["accent"], isDark) }
                ?.let { if (disabled) it.copy(alpha = it.alpha * 0.5f) else it }
                ?: chevronTint

            WithLayoutDirection(props["layout-direction"]) {
                val containerModifier = buildContainerModifier(
                    props = props,
                    isRoot = isRoot,
                    isDark = isDark,
                    nodeId = node.id,
                    replayKey = uiState.animationReplayToken(node),
                    onInvokeAction = onInvokeAction,
                    applyScroll = false,
                    parentFlexScope = parentFlexScope,
                )
                Column(modifier = containerModifier) {
                    var headerMod = Modifier.fillMaxWidth().heightIn(min = 36.dp)
                    if (headerRadius != null && headerRadius > 0.dp) {
                        headerMod = headerMod.clip(RoundedCornerShape(headerRadius))
                    }
                    if (headerBg != null) {
                        headerMod = headerMod.background(headerBg)
                    }
                    headerMod = headerMod.clickable(enabled = !disabled) {
                        val next = !expanded
                        if (bound != null) {
                            onSetState(bound.stateName, RuntimeValue.BoolVal(next))
                        }
                        if (changeAction != null) {
                            onInvokeAction(changeAction.name, changeAction.args)
                        }
                    }
                    if (headerPad != null && headerPad.anyPositive) {
                        headerMod = headerMod.padding(
                            start = headerPad.left.dp,
                            top = headerPad.top.dp,
                            end = headerPad.right.dp,
                            bottom = headerPad.bottom.dp,
                        )
                    }
                    if (headerNode != null) {
                        headerMod = headerMod.testTag(headerNode.id)
                    }
                    WithLayoutDirection(headerProps?.get("layout-direction")) {
                        Row(
                            modifier = headerMod,
                            verticalAlignment = if (headerNode != null) headerVerticalAlign else Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(headerGap),
                        ) {
                            if (headerNode != null && headerChildren.isNotEmpty()) {
                                Row(
                                    modifier = Modifier.weight(1f),
                                    verticalAlignment = headerVerticalAlign,
                                    horizontalArrangement = Arrangement.spacedBy(headerGap),
                                ) {
                                    headerChildren.forEach { child ->
                                        key(child.id) {
                                            RefinelNodeRendererImpl(
                                                node = child,
                                                uiState = uiState,
                                                isRoot = false,
                                                onInvokeAction = onInvokeAction,
                                                onInvokeEvent = onInvokeEvent,
                                                onSetState = onSetState,
                                                ancestorScrollV = ancestorScrollV,
                                                ancestorScrollH = ancestorScrollH,
                                                assetBaseUrl = assetBaseUrl,
                                                parentFlexScope = RefinelFlexScope.Row(this),
                                            )
                                        }
                                    }
                                }
                            } else {
                                if (iconName != null) {
                                    RefinelResolvedIcon(
                                        prop = props["icon"],
                                        fallbackName = iconName,
                                        size = 16.dp,
                                        color = chevronTint,
                                    )
                                }
                                BasicText(
                                    text = applyTextTransform(label, props),
                                    style = TextStyle(
                                        fontSize = sizeNum.sp,
                                        fontWeight = fontWeight,
                                        fontFamily = fontFamily,
                                        color = fg,
                                    ),
                                    modifier = Modifier.weight(1f),
                                )
                            }
                            RefinelChevronIcon(expanded = expanded, tint = headerChevronTint)
                        }
                    }
                    androidx.compose.animation.AnimatedVisibility(
                        visible = expanded,
                        enter = expandVertically(tween(220, easing = FastOutSlowInEasing)) + fadeIn(tween(220)),
                        exit = shrinkVertically(tween(220, easing = FastOutSlowInEasing)) + fadeOut(tween(220)),
                    ) {
                        Column(
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(top = gap),
                            verticalArrangement = Arrangement.spacedBy(gap),
                        ) {
                            visibleChildren.forEach { child ->
                                key(child.id) {
                                    RefinelNodeRendererImpl(
                                        node = child,
                                        uiState = uiState,
                                        isRoot = false,
                                        onInvokeAction = onInvokeAction,
                                        onInvokeEvent = onInvokeEvent,
                                        onSetState = onSetState,
                                        ancestorScrollV = ancestorScrollV,
                                        ancestorScrollH = ancestorScrollH,
                                        assetBaseUrl = assetBaseUrl,
                                        parentFlexScope = RefinelFlexScope.Column(this),
                                    )
                                }
                            }
                        }
                    }
                }
            }
        }

        "divider" -> {
            val vertical = keywordValue(props["orientation"]) == "vertical"
            val thickness = numberValue(props["thickness"]) ?: 1.0
            val color = colorValue(props["color"], isDark) ?: defaultForeground.copy(alpha = 0.2f)
            val baseMod = buildLeafModifier(
                props = props,
                isRoot = isRoot,
                isDark = isDark,
                nodeId = node.id,
                replayKey = uiState.animationReplayToken(node),
                defaultHorizontalPadding = null,
                defaultVerticalPadding = null,
                alwaysClip = false,
                parentFlexScope = parentFlexScope,
            )
            Box(
                modifier = (if (vertical) {
                    baseMod.fillMaxHeight().width(thickness.dp)
                } else {
                    baseMod.fillMaxWidth().height(thickness.dp)
                }).background(color),
            )
        }

        "if" -> {
            val transitionKind = resolveTransitionKind(props["transition"])
            if (transitionKind == null) {
                val activeChild = node.children.firstOrNull()
                if (activeChild != null) {
                    key(node.id) {
                        RefinelNodeRendererImpl(
                            node = activeChild,
                            uiState = uiState,
                            isRoot = isRoot,
                            onInvokeAction = onInvokeAction,
                            onInvokeEvent = onInvokeEvent,
                            onSetState = onSetState,
                            ancestorScrollV = ancestorScrollV,
                            ancestorScrollH = ancestorScrollH,
                            assetBaseUrl = assetBaseUrl,
                            parentFlexScope = parentFlexScope,
                        )
                    }
                }
            } else {
                val durationMs = (numberValue(props["duration"])?.let { kotlin.math.round(it).toInt() } ?: 250)
                    .coerceAtLeast(1)
                val isVisible = node.activeBranch ?: node.children.isNotEmpty()
                val currentChild = node.children.firstOrNull()
                var cachedChild by remember(node.id) { mutableStateOf(currentChild) }
                var lastTrueChild by remember(node.id) { mutableStateOf(if (isVisible) currentChild else null) }
                var lastFalseChild by remember(node.id) { mutableStateOf(if (!isVisible) currentChild else null) }
                var seenTwoBranch by remember(node.id) { mutableStateOf(!isVisible && currentChild != null) }
                val prevBranch = remember(node.id) { mutableStateOf(isVisible) }
                if (isVisible && currentChild != null) {
                    lastTrueChild = currentChild
                }
                if (!isVisible && currentChild != null) {
                    lastFalseChild = currentChild
                    seenTwoBranch = true
                }
                if (currentChild != null) {
                    cachedChild = currentChild
                }
                val isRtl = LocalLayoutDirection.current == LayoutDirection.Rtl
                val enter = when (transitionKind) {
                    "fade" -> fadeIn(tween(durationMs, easing = FastOutSlowInEasing))
                    "scale" -> scaleIn(tween(durationMs, easing = FastOutSlowInEasing), initialScale = 0.85f) +
                        fadeIn(tween(durationMs, easing = FastOutSlowInEasing))
                    "slide-up" -> slideInVertically(tween(durationMs, easing = FastOutSlowInEasing)) { it } +
                        fadeIn(tween(durationMs, easing = FastOutSlowInEasing))
                    "slide-down" -> slideInVertically(tween(durationMs, easing = FastOutSlowInEasing)) { -it } +
                        fadeIn(tween(durationMs, easing = FastOutSlowInEasing))
                    "slide-left" -> slideInHorizontally(tween(durationMs, easing = FastOutSlowInEasing)) { if (isRtl) -it else it } +
                        fadeIn(tween(durationMs, easing = FastOutSlowInEasing))
                    "slide-right" -> slideInHorizontally(tween(durationMs, easing = FastOutSlowInEasing)) { if (isRtl) it else -it } +
                        fadeIn(tween(durationMs, easing = FastOutSlowInEasing))
                    else -> fadeIn(tween(durationMs, easing = FastOutSlowInEasing))
                }
                val exit = when (transitionKind) {
                    "fade" -> fadeOut(tween(durationMs, easing = FastOutSlowInEasing))
                    "scale" -> scaleOut(tween(durationMs, easing = FastOutSlowInEasing), targetScale = 0.85f) +
                        fadeOut(tween(durationMs, easing = FastOutSlowInEasing))
                    "slide-up" -> slideOutVertically(tween(durationMs, easing = FastOutSlowInEasing)) { it } +
                        fadeOut(tween(durationMs, easing = FastOutSlowInEasing))
                    "slide-down" -> slideOutVertically(tween(durationMs, easing = FastOutSlowInEasing)) { -it } +
                        fadeOut(tween(durationMs, easing = FastOutSlowInEasing))
                    "slide-left" -> slideOutHorizontally(tween(durationMs, easing = FastOutSlowInEasing)) { if (isRtl) -it else it } +
                        fadeOut(tween(durationMs, easing = FastOutSlowInEasing))
                    "slide-right" -> slideOutHorizontally(tween(durationMs, easing = FastOutSlowInEasing)) { if (isRtl) it else -it } +
                        fadeOut(tween(durationMs, easing = FastOutSlowInEasing))
                    else -> fadeOut(tween(durationMs, easing = FastOutSlowInEasing))
                }
                if (seenTwoBranch) {
                    val transitionState = remember(node.id) { MutableTransitionState(prevBranch.value) }
                    transitionState.targetState = isVisible
                    prevBranch.value = isVisible
                    val transition = rememberTransition(transitionState, label = node.id)
                    key(node.id) {
                        transition.AnimatedContent(
                            transitionSpec = { enter togetherWith exit },
                        ) { branch ->
                            val branchChild = if (branch) lastTrueChild else lastFalseChild
                            if (branchChild != null) {
                                RefinelNodeRendererImpl(
                                    node = branchChild,
                                    uiState = uiState,
                                    isRoot = isRoot,
                                    onInvokeAction = onInvokeAction,
                                    onInvokeEvent = onInvokeEvent,
                                    onSetState = onSetState,
                                    ancestorScrollV = ancestorScrollV,
                                    ancestorScrollH = ancestorScrollH,
                                    assetBaseUrl = assetBaseUrl,
                                    parentFlexScope = null,
                                )
                            }
                        }
                    }
                } else {
                    prevBranch.value = isVisible
                    LaunchedEffect(node.id, isVisible, durationMs) {
                        if (!isVisible) {
                            delay(durationMs.toLong() + 64L)
                            cachedChild = null
                        }
                    }
                    val renderedChild = currentChild ?: cachedChild
                    key(node.id) {
                        androidx.compose.animation.AnimatedVisibility(
                            visible = isVisible,
                            enter = enter,
                            exit = exit,
                        ) {
                            if (renderedChild != null) {
                                RefinelNodeRendererImpl(
                                    node = renderedChild,
                                    uiState = uiState,
                                    isRoot = isRoot,
                                    onInvokeAction = onInvokeAction,
                                    onInvokeEvent = onInvokeEvent,
                                    onSetState = onSetState,
                                    ancestorScrollV = ancestorScrollV,
                                    ancestorScrollH = ancestorScrollH,
                                    assetBaseUrl = assetBaseUrl,
                                    parentFlexScope = null,
                                )
                            }
                        }
                    }
                }
            }
        }

        "for" -> {
            node.children.forEach { child ->
                key(child.id) {
                    RefinelNodeRendererImpl(
                        node = child,
                        uiState = uiState,
                        isRoot = false,
                        onInvokeAction = onInvokeAction,
                        onInvokeEvent = onInvokeEvent,
                        onSetState = onSetState,
                        ancestorScrollV = ancestorScrollV,
                        ancestorScrollH = ancestorScrollH,
                        assetBaseUrl = assetBaseUrl,
                        parentFlexScope = parentFlexScope,
                    )
                }
            }
        }

        else -> {
            val modifier = (if (isRoot) Modifier.fillMaxSize().refinelSafeAreaPadding(props, true) else Modifier)
                .applyFlexWeight(props, parentFlexScope)
                .testTag(node.id)
            BasicText(
                text = node.kind,
                style = TextStyle(
                    fontSize = 12.sp,
                    fontFamily = FontFamily.Monospace,
                    color = defaultForeground.copy(alpha = 0.6f),
                ),
                modifier = modifier,
            )
        }
    }

    if (isRoot) {
        // Unified screen-root overlay pass in strict z-order: sheet < dialog < alert.
        RefinelSheetOverlayHost(
            root = node,
            uiState = uiState,
            isDark = isDark,
            onSetState = onSetState,
            onInvokeAction = onInvokeAction,
            onInvokeEvent = onInvokeEvent,
            assetBaseUrl = assetBaseUrl,
        )
        RefinelDialogOverlayHost(
            root = node,
            uiState = uiState,
            isDark = isDark,
            onSetState = onSetState,
            onInvokeAction = onInvokeAction,
            onInvokeEvent = onInvokeEvent,
            assetBaseUrl = assetBaseUrl,
        )
        RefinelAlertOverlayHost(
            root = node,
            uiState = uiState,
            defaultForeground = defaultForeground,
            onSetState = onSetState,
            onInvokeAction = onInvokeAction,
        )
    }
}

@Composable
private fun WithLayoutDirection(
    prop: ResolvedPropValue?,
    content: @Composable () -> Unit,
) {
    val dir = resolveLayoutDirection(prop)
    if (dir != null) {
        CompositionLocalProvider(LocalLayoutDirection provides dir) {
            content()
        }
    } else {
        content()
    }
}

@Composable
private fun RefinelChevronIcon(
    expanded: Boolean,
    tint: Color,
) {
    val rotation by animateFloatAsState(
        targetValue = if (expanded) 90f else 0f,
        animationSpec = tween(durationMillis = 220, easing = FastOutSlowInEasing),
        label = "refinel_disclosure_chevron",
    )
    Canvas(
        modifier = Modifier
            .size(14.dp)
            .graphicsLayer { rotationZ = rotation },
    ) {
        val path = Path().apply {
            moveTo(size.width * 0.35f, size.height * 0.2f)
            lineTo(size.width * 0.7f, size.height * 0.5f)
            lineTo(size.width * 0.35f, size.height * 0.8f)
        }
        drawPath(
            path = path,
            color = tint,
            style = Stroke(
                width = 2.dp.toPx(),
                cap = StrokeCap.Round,
                join = StrokeJoin.Round,
            ),
        )
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun RefinelPullToRefreshHost(
    nodeId: String,
    refreshAction: ResolvedPropValue.Action,
    outerModifier: Modifier,
    onInvokeAction: (String, List<RuntimeValue>) -> Unit,
    content: @Composable () -> Unit,
) {
    var isRefreshing by remember(nodeId) { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    PullToRefreshBox(
        isRefreshing = isRefreshing,
        onRefresh = {
            if (!isRefreshing) {
                isRefreshing = true
                scope.launch {
                    try {
                        onInvokeAction(refreshAction.name, refreshAction.args)
                        delay(350L)
                    } finally {
                        isRefreshing = false
                    }
                }
            }
        },
        modifier = outerModifier,
    ) {
        content()
    }
}

private fun neutralSurfaceColor(isDark: Boolean): Color =
    if (isDark) Color(0xFF1C1C1E) else Color(0xFFFFFFFF)

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun RefinelSheetOverlayHost(
    root: RenderNode,
    uiState: RefinelUiState,
    isDark: Boolean,
    onSetState: (String, RuntimeValue) -> Unit,
    onInvokeAction: (String, List<RuntimeValue>) -> Unit,
    onInvokeEvent: (String, String) -> Unit,
    assetBaseUrl: String?,
) {
    val openSheets = remember(root, uiState.remotePreviewOverrides) {
        collectSheetNodes(root).mapNotNull { sheetNode ->
            val sheetProps = uiState.effectiveProps(sheetNode)
            val visible = (sheetProps["visible"] as? ResolvedPropValue.Bool)?.value != false
            val bound = sheetProps["bind"] as? ResolvedPropValue.StateBind
            if (visible && bound?.value == "true") sheetNode to sheetProps else null
        }
    }
    openSheets.forEach { (sheetNode, sheetProps) ->
        key("sheet:${sheetNode.id}") {
            val bound = sheetProps["bind"] as? ResolvedPropValue.StateBind
            val onDismiss = actionValue(sheetProps["on-dismiss"])
            val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
            val transitionSpec = resolveTransitionSpec(sheetProps)
            val hasBackdropBlur = (numberValue(sheetProps["backdrop-blur"]) ?: 0.0) > 0.0
            val bgIsGradient = sheetProps["bg"] is ResolvedPropValue.LinearGradient ||
                sheetProps["bg"] is ResolvedPropValue.RadialGradient
            val containerColor = if (bgIsGradient || hasBackdropBlur || sheetProps["bg"] == null) {
                neutralSurfaceColor(isDark)
            } else {
                animateRefinelColor(
                    colorValue(sheetProps["bg"], isDark) ?: neutralSurfaceColor(isDark),
                    transitionSpec,
                    "bg",
                )
            }
            val radii = if (hasUnevenCornerRadius(sheetProps)) {
                animatedCornerRadii(sheetProps, defaultRadius = 0.0, transitionSpec = transitionSpec)
            } else {
                val baseR = animateRefinelDp(
                    (numberValue(sheetProps["radius"]) ?: 16.0).coerceAtLeast(0.0).dp,
                    transitionSpec,
                    "radius",
                )
                val botR = if (sheetProps.containsKey("radius")) baseR else 0.dp
                RefinelCornerRadii(baseR.value.toDouble(), baseR.value.toDouble(), botR.value.toDouble(), botR.value.toDouble())
            }
            val shape = radii.toShape()
            val padEdges = resolvedPaddingEdges(sheetProps)
            val gap = (numberValue(sheetProps["gap"]) ?: 0.0).dp
            val maxH = numberValue(sheetProps["max-height"])
            val shouldClip = boolValue(sheetProps["clip"]) ?: hasAnyCornerRadius(sheetProps)
            val anchor = alignAnchor(keywordValue(sheetProps["align"]))
            val alignment = when (anchor.horizontal) {
                0 -> Alignment.Start
                2 -> Alignment.End
                else -> Alignment.CenterHorizontally
            }
            val visibleChildren = filterNonOverlayChildren(sheetNode.children)
            val sheetMod = Modifier
                .testTag(sheetNode.id)
                .refinelShadow(sheetProps, isDark, radii, transitionSpec)
            var colMod = Modifier.fillMaxWidth()
            if (maxH != null && maxH > 0.0) {
                colMod = colMod.heightIn(max = maxH.dp)
            }
            if (shouldClip) {
                colMod = colMod.clip(shape)
            }
            if (bgIsGradient || hasBackdropBlur) {
                colMod = colMod.refinelBackground(sheetProps, isDark, transitionSpec)
            }
            colMod = colMod
                .refinelBorder(sheetProps, isDark, radii, transitionSpec)
                .padding(
                    start = padEdges.left.dp,
                    top = padEdges.top.dp,
                    end = padEdges.right.dp,
                    bottom = padEdges.bottom.dp,
                )
                .refinelVisualEffects(sheetProps, transitionSpec)

            ModalBottomSheet(
                onDismissRequest = {
                    if (bound != null) {
                        onSetState(bound.stateName, RuntimeValue.BoolVal(false))
                    }
                    if (onDismiss != null) {
                        onInvokeAction(onDismiss.name, onDismiss.args)
                    }
                },
                sheetState = sheetState,
                containerColor = containerColor,
                dragHandle = null,
                shape = shape,
                modifier = sheetMod,
            ) {
                WithLayoutDirection(sheetProps["layout-direction"]) {
                    Column(
                        modifier = colMod,
                        verticalArrangement = Arrangement.spacedBy(gap),
                        horizontalAlignment = alignment,
                    ) {
                        visibleChildren.forEach { child ->
                            key(child.id) {
                                RefinelNodeRendererImpl(
                                    node = child,
                                    uiState = uiState,
                                    isRoot = false,
                                    onInvokeAction = onInvokeAction,
                                    onInvokeEvent = onInvokeEvent,
                                    onSetState = onSetState,
                                    ancestorScrollV = false,
                                    ancestorScrollH = false,
                                    assetBaseUrl = assetBaseUrl,
                                    parentFlexScope = RefinelFlexScope.Column(this),
                                )
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun RefinelDialogOverlayHost(
    root: RenderNode,
    uiState: RefinelUiState,
    isDark: Boolean,
    onSetState: (String, RuntimeValue) -> Unit,
    onInvokeAction: (String, List<RuntimeValue>) -> Unit,
    onInvokeEvent: (String, String) -> Unit,
    assetBaseUrl: String?,
) {
    val openDialogs = remember(root, uiState.remotePreviewOverrides) {
        collectDialogNodes(root).mapNotNull { dialogNode ->
            val dialogProps = uiState.effectiveProps(dialogNode)
            val visible = (dialogProps["visible"] as? ResolvedPropValue.Bool)?.value != false
            val bound = dialogProps["bind"] as? ResolvedPropValue.StateBind
            if (visible && bound?.value == "true") dialogNode to dialogProps else null
        }
    }
    openDialogs.forEach { (dialogNode, dialogProps) ->
        key("dialog:${dialogNode.id}") {
            val bound = dialogProps["bind"] as? ResolvedPropValue.StateBind
            val onDismiss = actionValue(dialogProps["on-dismiss"])
            val dismissible = boolValue(dialogProps["dismissible"]) ?: true
            val maxW = numberValue(dialogProps["max-width"]) ?: 420.0
            val maxH = numberValue(dialogProps["max-height"])
            val explicitW = numberValue(dialogProps["width"])
            val transitionSpec = resolveTransitionSpec(dialogProps)
            val radii = animatedCornerRadii(dialogProps, defaultRadius = 16.0, transitionSpec = transitionSpec)
            val shape = radii.toShape()
            val shouldClip = boolValue(dialogProps["clip"]) ?: true
            val padEdges = resolvedPaddingEdges(dialogProps, defaultH = 20.0, defaultV = 20.0)
            val gap = (numberValue(dialogProps["gap"]) ?: 0.0).dp
            val anchor = alignAnchor(keywordValue(dialogProps["align"]))
            val alignment = when (anchor.horizontal) {
                0 -> Alignment.Start
                2 -> Alignment.End
                else -> Alignment.CenterHorizontally
            }
            val visibleChildren = filterNonOverlayChildren(dialogNode.children)

            // Exact B5 dialogCardModifier order:
            // 1. 24.dp outer horizontal margin + width/maxWidth/maxHeight
            var cardMod = Modifier.padding(horizontal = 24.dp)
            cardMod = if (explicitW != null) {
                cardMod.width(minOf(explicitW, maxW).dp)
            } else {
                cardMod.fillMaxWidth().widthIn(max = maxW.dp)
            }
            if (maxH != null && maxH > 0.0) {
                cardMod = cardMod.heightIn(max = maxH.dp)
            }
            // 2. Shadow
            cardMod = cardMod.refinelShadow(dialogProps, isDark, radii, transitionSpec)
            // 3. Clip + Background (with adaptive neutral default)
            if (shouldClip) {
                cardMod = cardMod.clip(shape)
            }
            val hasBackdropBlur = (numberValue(dialogProps["backdrop-blur"]) ?: 0.0) > 0.0
            val bgShape = if (!shouldClip) shape else null
            cardMod = if (dialogProps["bg"] != null) {
                cardMod.refinelBackground(dialogProps, isDark, transitionSpec, shape = bgShape)
            } else if (hasBackdropBlur) {
                cardMod.refinelBackground(dialogProps, isDark, transitionSpec, shape = bgShape)
            } else if (bgShape != null) {
                cardMod.background(neutralSurfaceColor(isDark), bgShape)
            } else {
                cardMod.background(neutralSurfaceColor(isDark))
            }
            // 4. Border
            cardMod = cardMod.refinelBorder(dialogProps, isDark, radii, transitionSpec)
            // 5. Inner padding + visual effects + testTag
            cardMod = cardMod
                .padding(
                    start = padEdges.left.dp,
                    top = padEdges.top.dp,
                    end = padEdges.right.dp,
                    bottom = padEdges.bottom.dp,
                )
                .refinelVisualEffects(dialogProps, transitionSpec)
                .testTag(dialogNode.id)

            Dialog(
                onDismissRequest = {
                    if (dismissible) {
                        if (bound != null) {
                            onSetState(bound.stateName, RuntimeValue.BoolVal(false))
                        }
                        if (onDismiss != null) {
                            onInvokeAction(onDismiss.name, onDismiss.args)
                        }
                    }
                },
                properties = DialogProperties(
                    dismissOnBackPress = dismissible,
                    dismissOnClickOutside = dismissible,
                    usePlatformDefaultWidth = false,
                ),
            ) {
                WithLayoutDirection(dialogProps["layout-direction"]) {
                    Column(
                        modifier = cardMod,
                        verticalArrangement = Arrangement.spacedBy(gap),
                        horizontalAlignment = alignment,
                    ) {
                        visibleChildren.forEach { child ->
                            key(child.id) {
                                RefinelNodeRendererImpl(
                                    node = child,
                                    uiState = uiState,
                                    isRoot = false,
                                    onInvokeAction = onInvokeAction,
                                    onInvokeEvent = onInvokeEvent,
                                    onSetState = onSetState,
                                    ancestorScrollV = false,
                                    ancestorScrollH = false,
                                    assetBaseUrl = assetBaseUrl,
                                    parentFlexScope = RefinelFlexScope.Column(this),
                                )
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun RefinelAlertOverlayHost(
    root: RenderNode,
    uiState: RefinelUiState,
    defaultForeground: Color,
    onSetState: (String, RuntimeValue) -> Unit,
    onInvokeAction: (String, List<RuntimeValue>) -> Unit,
) {
    val openAlerts = remember(root, uiState.remotePreviewOverrides) {
        collectAlertNodes(root).mapNotNull { alertNode ->
            val alertProps = uiState.effectiveProps(alertNode)
            val bound = alertProps["bind"] as? ResolvedPropValue.StateBind
            if (bound?.value == "true") alertNode to alertProps else null
        }
    }
    openAlerts.forEach { (alertNode, alertProps) ->
        key("alert:${alertNode.id}") {
            val bound = alertProps["bind"] as? ResolvedPropValue.StateBind
            val title = stringValue(alertProps["title"]) ?: ""
            val message = stringValue(alertProps["message"])
            val confirmLabel = stringValue(alertProps["confirm-label"]) ?: "OK"
            val cancelLabel = stringValue(alertProps["cancel-label"])
            val onConfirm = actionValue(alertProps["on-confirm"])
            val onDismiss = actionValue(alertProps["on-dismiss"])
            val hasCancel = !cancelLabel.isNullOrEmpty()
            AlertDialog(
                onDismissRequest = {
                    if (hasCancel) {
                        if (bound != null) {
                            onSetState(bound.stateName, RuntimeValue.BoolVal(false))
                        }
                        if (onDismiss != null) {
                            onInvokeAction(onDismiss.name, onDismiss.args)
                        }
                    }
                },
                properties = DialogProperties(
                    dismissOnBackPress = hasCancel,
                    dismissOnClickOutside = false,
                ),
                title = {
                    BasicText(
                        text = title,
                        style = TextStyle(
                            fontSize = 18.sp,
                            fontWeight = FontWeight.SemiBold,
                            color = defaultForeground,
                        ),
                    )
                },
                text = message?.let { msg ->
                    {
                        BasicText(
                            text = msg,
                            style = TextStyle(fontSize = 14.sp, color = defaultForeground.copy(alpha = 0.8f)),
                        )
                    }
                },
                confirmButton = {
                    TextButton(
                        onClick = {
                            if (bound != null) {
                                onSetState(bound.stateName, RuntimeValue.BoolVal(false))
                            }
                            if (onConfirm != null) {
                                onInvokeAction(onConfirm.name, onConfirm.args)
                            }
                        },
                    ) {
                        BasicText(
                            text = confirmLabel,
                            style = TextStyle(fontWeight = FontWeight.SemiBold, color = Color(0xFF2563EB)),
                        )
                    }
                },
                dismissButton = if (hasCancel) {
                    {
                        TextButton(
                            onClick = {
                                if (bound != null) {
                                    onSetState(bound.stateName, RuntimeValue.BoolVal(false))
                                }
                                if (onDismiss != null) {
                                    onInvokeAction(onDismiss.name, onDismiss.args)
                                }
                            },
                        ) {
                            BasicText(
                                text = cancelLabel ?: "Cancel",
                                style = TextStyle(color = defaultForeground.copy(alpha = 0.7f)),
                            )
                        }
                    }
                } else {
                    null
                },
            )
        }
    }
}

@Composable
private fun RefinelTextFieldNode(
    nodeId: String,
    placeholder: String,
    stateName: String?,
    externalValue: String,
    props: Map<String, ResolvedPropValue>,
    isRoot: Boolean,
    isDark: Boolean,
    replayKey: Int,
    textStyle: TextStyle,
    placeholderStyle: TextStyle,
    onSetState: (String, RuntimeValue) -> Unit,
    onSubmit: (() -> Unit)? = null,
    enabled: Boolean = true,
    singleLine: Boolean = true,
    minLines: Int = 1,
    minHeightDp: Dp? = null,
    contentAlignment: Alignment = Alignment.CenterStart,
    imeAction: ImeAction = ImeAction.Default,
    keyboardType: KeyboardType = KeyboardType.Text,
    maxLength: Int? = null,
    parentFlexScope: RefinelFlexScope? = null,
    visualTransformation: VisualTransformation = VisualTransformation.None,
) {
    var localText by remember(nodeId, stateName) { mutableStateOf(externalValue) }
    val pendingEchoes = remember(nodeId, stateName) { mutableStateListOf<String>() }

    LaunchedEffect(externalValue) {
        val echoIndex = pendingEchoes.indexOf(externalValue)
        if (echoIndex >= 0) {
            repeat(echoIndex + 1) { pendingEchoes.removeAt(0) }
        } else {
            pendingEchoes.clear()
            if (localText != externalValue) {
                localText = externalValue
            }
        }
    }

    var fieldModifier = buildLeafModifier(
        props = props,
        isRoot = isRoot,
        isDark = isDark,
        nodeId = nodeId,
        replayKey = replayKey,
        defaultHorizontalPadding = 12.dp,
        defaultVerticalPadding = 10.dp,
        alwaysClip = true,
        parentFlexScope = parentFlexScope,
    )
    if (minHeightDp != null) {
        fieldModifier = fieldModifier.heightIn(min = minHeightDp)
    }

    val keyboardOptions = KeyboardOptions(
        keyboardType = keyboardType,
        imeAction = if (singleLine) imeAction else ImeAction.Default,
    )
    val keyboardActions = if (onSubmit != null && singleLine) {
        KeyboardActions(
            onDone = { onSubmit() },
            onGo = { onSubmit() },
            onNext = { onSubmit() },
            onSearch = { onSubmit() },
            onSend = { onSubmit() },
        )
    } else {
        KeyboardActions.Default
    }

    BasicTextField(
        value = localText,
        onValueChange = { nextValue ->
            if (!enabled) return@BasicTextField
            val truncated = if (maxLength != null) {
                refinelTruncateScalars(nextValue, maxLength)
            } else {
                nextValue
            }
            if (truncated == localText) return@BasicTextField
            localText = truncated
            if (stateName != null) {
                pendingEchoes.add(truncated)
                if (pendingEchoes.size > 32) {
                    pendingEchoes.removeAt(0)
                }
                onSetState(stateName, RuntimeValue.StringVal(truncated))
            }
        },
        enabled = enabled,
        singleLine = singleLine,
        minLines = if (singleLine) 1 else minLines,
        visualTransformation = visualTransformation,
        keyboardOptions = keyboardOptions,
        keyboardActions = keyboardActions,
        textStyle = textStyle,
        cursorBrush = SolidColor(textStyle.color),
        modifier = fieldModifier,
        decorationBox = { innerTextField ->
            Box(contentAlignment = contentAlignment) {
                if (localText.isEmpty()) {
                    BasicText(text = placeholder, style = placeholderStyle)
                }
                innerTextField()
            }
        },
    )
}

@Composable
private fun RefinelDevImage(
    src: String,
    alt: String,
    contentScale: ContentScale,
    assetBaseUrl: String?,
    modifier: Modifier = Modifier,
) {
    val context = LocalContext.current
    var bitmap by remember(src, assetBaseUrl) { mutableStateOf<ImageBitmap?>(null) }

    LaunchedEffect(src, assetBaseUrl) {
        bitmap = if (src.isBlank()) {
            null
        } else {
            withContext(Dispatchers.IO) {
                runCatching {
                    if (src.startsWith("http://") || src.startsWith("https://")) {
                        URL(src).openConnection().getInputStream().use { stream ->
                            BitmapFactory.decodeStream(stream)?.asImageBitmap()
                        }
                    } else {
                        val relPath = normalizeAssetRelativePath(src)
                        val fromAssets = runCatching {
                            context.assets.open(relPath).use { stream ->
                                BitmapFactory.decodeStream(stream)?.asImageBitmap()
                            }
                        }.getOrNull()
                        if (fromAssets != null) {
                            fromAssets
                        } else {
                            val resName = sanitizeDrawableResourceName(src)
                            val resId = if (resName.isNotEmpty()) {
                                context.resources.getIdentifier(resName, "drawable", context.packageName)
                            } else {
                                0
                            }
                            if (resId != 0) {
                                BitmapFactory.decodeResource(context.resources, resId)?.asImageBitmap()
                            } else if (!assetBaseUrl.isNullOrBlank()) {
                                URL("$assetBaseUrl/assets/$relPath").openConnection().getInputStream().use { stream ->
                                    BitmapFactory.decodeStream(stream)?.asImageBitmap()
                                }
                            } else {
                                null
                            }
                        }
                    }
                }.getOrNull()
            }
        }
    }

    val loaded = bitmap
    if (loaded != null) {
        Image(
            bitmap = loaded,
            contentDescription = alt.ifEmpty { null },
            contentScale = contentScale,
            modifier = modifier,
        )
    } else {
        Box(
            modifier = modifier
                .background(Color.Gray.copy(alpha = 0.12f))
                .semantics {
                    if (alt.isNotEmpty()) {
                        contentDescription = alt
                    }
                },
        )
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun RefinelDatePickerNode(
    nodeId: String,
    props: Map<String, ResolvedPropValue>,
    isRoot: Boolean,
    isDark: Boolean,
    defaultForeground: Color,
    replayKey: Int,
    onSetState: (String, RuntimeValue) -> Unit,
    onInvokeAction: (String, List<RuntimeValue>) -> Unit,
    parentFlexScope: RefinelFlexScope? = null,
) {
    val bound = props["bind"] as? ResolvedPropValue.StateBind
    val currentVal = bound?.value ?: ""
    val placeholder = stringValue(props["placeholder"]) ?: "Select date"
    val disabled = boolValue(props["disabled"]) == true
    val minMillis = parseIsoDateToUtcMillis(stringValue(props["min"]))
    val maxMillis = parseIsoDateToUtcMillis(stringValue(props["max"]))
    val accent = colorValue(props["accent"], isDark)
    val changeAction = actionValue(props["on-change"])
    val sizeNum = numberValue(props["size"]) ?: 16.0
    val fontWeight = RefinelTypography.fontWeight(keywordValue(props["weight"]), FontWeight.Normal)
    val fontFamily = RefinelTypography.fontFamily(props["font"])
    val fg = (colorValue(props["color"], isDark) ?: defaultForeground)
        .let { if (disabled) it.copy(alpha = it.alpha * 0.5f) else it }

    var showPicker by remember(nodeId) { mutableStateOf(false) }

    val triggerModifier = buildLeafModifier(
        props = props,
        isRoot = isRoot,
        isDark = isDark,
        nodeId = nodeId,
        replayKey = replayKey,
        defaultHorizontalPadding = 12.dp,
        defaultVerticalPadding = 10.dp,
        alwaysClip = true,
        parentFlexScope = parentFlexScope,
    )

    Box(
        modifier = triggerModifier.clickable(enabled = !disabled) { showPicker = true },
        contentAlignment = Alignment.CenterStart,
    ) {
        BasicText(
            text = currentVal.ifEmpty { placeholder },
            style = TextStyle(
                fontSize = sizeNum.sp,
                fontWeight = fontWeight,
                fontFamily = fontFamily,
                color = if (currentVal.isEmpty()) fg.copy(alpha = 0.5f) else fg,
            ),
        )
    }

    if (showPicker) {
        val initialMillis = parseIsoDateToUtcMillis(currentVal)
        val selectableDates = remember(minMillis, maxMillis) {
            object : SelectableDates {
                override fun isSelectableDate(utcTimeMillis: Long): Boolean =
                    isUtcDateMillisInRange(utcTimeMillis, minMillis, maxMillis)
            }
        }
        val pickerState = rememberDatePickerState(
            initialSelectedDateMillis = initialMillis,
            selectableDates = selectableDates,
        )
        DatePickerDialog(
            onDismissRequest = { showPicker = false },
            confirmButton = {
                TextButton(
                    onClick = {
                        val selectedMillis = pickerState.selectedDateMillis
                        if (selectedMillis != null) {
                            val iso = formatUtcMillisToIsoDate(selectedMillis)
                            if (bound != null) {
                                onSetState(bound.stateName, RuntimeValue.StringVal(iso))
                            }
                            if (changeAction != null) {
                                onInvokeAction(changeAction.name, changeAction.args)
                            }
                        }
                        showPicker = false
                    },
                ) {
                    BasicText(
                        text = "OK",
                        style = TextStyle(color = accent ?: defaultForeground, fontWeight = FontWeight.SemiBold),
                    )
                }
            },
            dismissButton = {
                TextButton(onClick = { showPicker = false }) {
                    BasicText(
                        text = "Cancel",
                        style = TextStyle(color = defaultForeground.copy(alpha = 0.7f)),
                    )
                }
            },
        ) {
            DatePicker(state = pickerState)
        }
    }
}

internal data class RefinelLazyListEntry(
    val key: String,
    val node: RenderNode,
)

internal fun resolveScrollAxis(prop: ResolvedPropValue?): String = when (prop) {
    is ResolvedPropValue.Bool -> if (prop.value) "vertical" else "none"
    is ResolvedPropValue.Keyword -> prop.value.trimStart(':').lowercase()
    else -> "none"
}

internal fun shouldUseLazyStack(
    stackKind: String,
    scrollAxis: String,
    wraps: Boolean,
    ancestorScrollV: Boolean,
    ancestorScrollH: Boolean,
    children: List<RenderNode>,
): Boolean {
    if (wraps) return false
    if (hasTransitionedIfChild(children)) return false
    if (children.none { it.kind == "for" }) return false
    return when (stackKind) {
        "vstack" -> (scrollAxis == "vertical" || scrollAxis == "y") && !ancestorScrollV
        "hstack" -> (scrollAxis == "horizontal" || scrollAxis == "x") && !ancestorScrollH
        else -> false
    }
}

internal fun hasTransitionedIfChild(children: List<RenderNode>): Boolean =
    children.any { child ->
        child.kind == "if" && resolveTransitionKind(child.prop("transition")?.value) != null
    }

internal fun isOverlayNode(node: RenderNode): Boolean =
    node.kind == "alert" || node.kind == "sheet" || node.kind == "dialog"

internal fun filterNonOverlayChildren(children: List<RenderNode>): List<RenderNode> =
    children.filter { !isOverlayNode(it) }

internal fun filterNonAlertChildren(children: List<RenderNode>): List<RenderNode> =
    filterNonOverlayChildren(children)

internal fun collectSheetNodes(node: RenderNode): List<RenderNode> {
    val out = mutableListOf<RenderNode>()
    fun walk(current: RenderNode) {
        if (current.kind == "sheet") {
            out.add(current)
            return
        }
        if (current.kind == "dialog" || current.kind == "alert") return
        current.children.forEach(::walk)
    }
    walk(node)
    return out
}

internal fun collectDialogNodes(node: RenderNode): List<RenderNode> {
    val out = mutableListOf<RenderNode>()
    fun walk(current: RenderNode) {
        if (current.kind == "dialog") {
            out.add(current)
            return
        }
        if (current.kind == "sheet" || current.kind == "alert") return
        current.children.forEach(::walk)
    }
    walk(node)
    return out
}

internal fun collectAlertNodes(node: RenderNode): List<RenderNode> {
    val out = mutableListOf<RenderNode>()
    fun walk(current: RenderNode) {
        if (current.kind == "alert") {
            out.add(current)
            return
        }
        if (current.kind == "sheet" || current.kind == "dialog") return
        current.children.forEach(::walk)
    }
    walk(node)
    return out
}

@Composable
private fun RefinelInlineChildren(
    children: List<RenderNode>,
    rowScope: RowScope,
    uiState: RefinelUiState,
    onInvokeAction: (String, List<RuntimeValue>) -> Unit,
    onInvokeEvent: (String, String) -> Unit,
    onSetState: (String, RuntimeValue) -> Unit,
    ancestorScrollV: Boolean,
    ancestorScrollH: Boolean,
    assetBaseUrl: String?,
) {
    if (children.size == 1) {
        val child = children[0]
        key(child.id) {
            RefinelNodeRendererImpl(
                node = child,
                uiState = uiState,
                isRoot = false,
                onInvokeAction = onInvokeAction,
                onInvokeEvent = onInvokeEvent,
                onSetState = onSetState,
                ancestorScrollV = ancestorScrollV,
                ancestorScrollH = ancestorScrollH,
                assetBaseUrl = assetBaseUrl,
                parentFlexScope = RefinelFlexScope.Row(rowScope),
            )
        }
    } else {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            children.forEach { child ->
                key(child.id) {
                    RefinelNodeRendererImpl(
                        node = child,
                        uiState = uiState,
                        isRoot = false,
                        onInvokeAction = onInvokeAction,
                        onInvokeEvent = onInvokeEvent,
                        onSetState = onSetState,
                        ancestorScrollV = ancestorScrollV,
                        ancestorScrollH = ancestorScrollH,
                        assetBaseUrl = assetBaseUrl,
                        parentFlexScope = RefinelFlexScope.Row(this),
                    )
                }
            }
        }
    }
}

internal data class RefinelOptionItem(
    val id: String,
    val value: String,
    val label: String,
    val icon: String?,
    val disabled: Boolean,
    val node: RenderNode?,
    val props: Map<String, ResolvedPropValue>,
) {
    val hasRichChildren: Boolean
        get() = node != null && filterNonOverlayChildren(node.children).isNotEmpty()
}

internal fun resolveOptionItems(
    node: RenderNode,
    props: Map<String, ResolvedPropValue>,
    effectivePropsOf: (RenderNode) -> Map<String, ResolvedPropValue> = { optNode ->
        optNode.props.associate { it.name to it.value }
    },
): List<RefinelOptionItem> {
    val optionNodes = node.children.filter { it.kind == "option" }
    if (optionNodes.isNotEmpty()) {
        return optionNodes.map { optNode ->
            val optProps = effectivePropsOf(optNode)
            val value = stringValue(optProps["value"]) ?: ""
            val hasChildren = filterNonOverlayChildren(optNode.children).isNotEmpty()
            val label = stringValue(optProps["label"]) ?: if (hasChildren) "" else value
            val icon = iconValue(optProps["icon"])
            val disabled = boolValue(optProps["disabled"]) == true
            RefinelOptionItem(
                id = optNode.id,
                value = value,
                label = label,
                icon = icon,
                disabled = disabled,
                node = optNode,
                props = optProps,
            )
        }
    }
    val stringOptions = (props["options"] as? ResolvedPropValue.StringList)?.values ?: emptyList()
    return stringOptions.mapIndexed { idx, opt ->
        RefinelOptionItem(
            id = "${node.id}:opt:$idx",
            value = opt,
            label = opt,
            icon = null,
            disabled = false,
            node = null,
            props = emptyMap(),
        )
    }
}

internal fun resolveSelectedOptionLabel(
    options: List<RefinelOptionItem>,
    currentValue: String,
    placeholder: String,
): String {
    if (currentValue.isEmpty()) return placeholder
    val matched = options.firstOrNull { it.value == currentValue }
    return if (matched != null) matched.label.ifEmpty { matched.value } else currentValue
}

internal data class RefinelDisclosureParts(
    val header: RenderNode?,
    val bodyChildren: List<RenderNode>,
)

internal fun splitDisclosureParts(children: List<RenderNode>): RefinelDisclosureParts {
    val nonOverlays = filterNonOverlayChildren(children)
    val header = nonOverlays.firstOrNull { it.kind == "disclosure-header" }
    val body = nonOverlays.filter { it.kind != "disclosure-header" }
    return RefinelDisclosureParts(header = header, bodyChildren = body)
}

internal fun richLabelChildren(node: RenderNode): List<RenderNode> =
    filterNonOverlayChildren(node.children)

internal fun hasRichLabelChildren(node: RenderNode): Boolean =
    richLabelChildren(node).isNotEmpty()

internal fun resolveTabsPosition(prop: ResolvedPropValue?): String =
    if (keywordValue(prop)?.lowercase() == "bottom") "bottom" else "top"

internal fun clampTabIndex(index: Int, count: Int): Int =
    if (count <= 0) -1 else index.coerceIn(0, count - 1)

internal fun resolveActiveTabIndex(
    tabs: List<RenderNode>,
    boundValue: String,
    effectivePropsOf: (RenderNode) -> Map<String, ResolvedPropValue> = { tab ->
        tab.props.associate { it.name to it.value }
    },
): Int {
    if (tabs.isEmpty()) return -1
    val exactIdx = tabs.indexOfFirst { tab ->
        stringValue(effectivePropsOf(tab)["value"]) == boundValue
    }
    if (exactIdx >= 0) return exactIdx.coerceIn(0, tabs.lastIndex)
    val firstEnabled = tabs.indexOfFirst { tab ->
        boolValue(effectivePropsOf(tab)["disabled"]) != true
    }
    return (if (firstEnabled >= 0) firstEnabled else 0).coerceIn(0, tabs.lastIndex)
}

internal fun resolveFlexWeight(prop: ResolvedPropValue?): Float? {
    val raw = numberValue(prop) ?: return null
    if (!raw.isFinite() || raw <= 0.0) return null
    return raw.toFloat().coerceAtLeast(0.001f)
}

internal fun resolveKeyboardType(prop: ResolvedPropValue?): KeyboardType =
    when (keywordValue(prop)?.lowercase()) {
        "email" -> KeyboardType.Email
        "number" -> KeyboardType.Number
        "decimal" -> KeyboardType.Decimal
        "phone" -> KeyboardType.Phone
        "url" -> KeyboardType.Uri
        else -> KeyboardType.Text
    }

internal fun resolveMaxLength(prop: ResolvedPropValue?): Int? {
    val raw = numberValue(prop) ?: return null
    if (!raw.isFinite()) return null
    return round(raw).toInt().coerceAtLeast(0)
}

internal fun refinelTruncateScalars(text: String, maxLength: Int): String {
    if (maxLength <= 0) return ""
    val count = text.codePointCount(0, text.length)
    if (count <= maxLength) return text
    val endIndex = text.offsetByCodePoints(0, maxLength)
    return text.substring(0, endIndex)
}

internal fun resolveTransitionKind(prop: ResolvedPropValue?): String? {
    val kw = keywordValue(prop)?.lowercase() ?: return null
    return when (kw) {
        "fade", "scale", "slide-up", "slide-down", "slide-left", "slide-right" -> kw
        else -> null
    }
}

internal fun resolveLayoutDirection(prop: ResolvedPropValue?): LayoutDirection? =
    when (keywordValue(prop)?.lowercase()) {
        "ltr" -> LayoutDirection.Ltr
        "rtl" -> LayoutDirection.Rtl
        else -> null
    }

private fun hasExplicitHeight(props: Map<String, ResolvedPropValue>): Boolean =
    numberValue(props["height"]) != null ||
        percentValue(props["height"]) != null ||
        keywordValue(props["height"])?.equals("fill", ignoreCase = true) == true

private fun Modifier.applyFlexWeight(
    props: Map<String, ResolvedPropValue>,
    parentFlexScope: RefinelFlexScope?,
): Modifier {
    val weight = resolveFlexWeight(props["flex"]) ?: return this
    return when (parentFlexScope) {
        is RefinelFlexScope.Row -> with(parentFlexScope.scope) { this@applyFlexWeight.weight(weight, fill = true) }
        is RefinelFlexScope.Column -> with(parentFlexScope.scope) { this@applyFlexWeight.weight(weight, fill = true) }
        null -> this
    }
}

internal fun buildLazyListEntries(children: List<RenderNode>): List<RefinelLazyListEntry> {
    val result = mutableListOf<RefinelLazyListEntry>()
    val usedKeys = HashSet<String>()
    fun uniqueKey(base: String): String {
        if (usedKeys.add(base)) return base
        var suffix = 1
        while (!usedKeys.add("$base#$suffix")) {
            suffix += 1
        }
        return "$base#$suffix"
    }
    for (child in children) {
        if (isOverlayNode(child)) continue
        if (child.kind == "for") {
            child.children.forEachIndexed { idx, itemNode ->
                if (isOverlayNode(itemNode)) return@forEachIndexed
                val rawKey = if (itemNode.id.isNotEmpty()) {
                    "f:${child.id}:${itemNode.id}"
                } else {
                    "f:${child.id}:$idx"
                }
                result.add(RefinelLazyListEntry(key = uniqueKey(rawKey), node = itemNode))
            }
        } else {
            result.add(RefinelLazyListEntry(key = uniqueKey("s:${child.id}"), node = child))
        }
    }
    return result
}

internal data class RefinelEdgeInsets(
    val top: Double,
    val right: Double,
    val bottom: Double,
    val left: Double,
) {
    val anyPositive: Boolean
        get() = top > 0.0 || right > 0.0 || bottom > 0.0 || left > 0.0
}

internal fun resolvedPaddingEdges(
    props: Map<String, ResolvedPropValue>,
    defaultH: Double = 0.0,
    defaultV: Double = 0.0,
): RefinelEdgeInsets {
    val base = numberValue(props["padding"])
    val axisX = numberValue(props["padding-x"]) ?: base ?: defaultH
    val axisY = numberValue(props["padding-y"]) ?: base ?: defaultV
    return RefinelEdgeInsets(
        top = numberValue(props["padding-top"]) ?: axisY,
        right = numberValue(props["padding-right"]) ?: axisX,
        bottom = numberValue(props["padding-bottom"]) ?: axisY,
        left = numberValue(props["padding-left"]) ?: axisX,
    )
}

internal fun resolvedMarginEdges(props: Map<String, ResolvedPropValue>): RefinelEdgeInsets {
    val base = numberValue(props["margin"]) ?: 0.0
    val axisX = numberValue(props["margin-x"]) ?: base
    val axisY = numberValue(props["margin-y"]) ?: base
    return RefinelEdgeInsets(
        top = numberValue(props["margin-top"]) ?: axisY,
        right = numberValue(props["margin-right"]) ?: axisX,
        bottom = numberValue(props["margin-bottom"]) ?: axisY,
        left = numberValue(props["margin-left"]) ?: axisX,
    )
}

internal fun resolveImeAction(prop: ResolvedPropValue?, hasSubmit: Boolean): ImeAction {
    val kw = keywordValue(prop)?.lowercase()
    return when (kw) {
        "done" -> ImeAction.Done
        "go" -> ImeAction.Go
        "next" -> ImeAction.Next
        "search" -> ImeAction.Search
        "send" -> ImeAction.Send
        "default" -> ImeAction.Default
        else -> if (hasSubmit) ImeAction.Done else ImeAction.Default
    }
}

internal fun stepClampedValue(current: Double, delta: Double, minVal: Double, maxVal: Double): Double =
    (current + delta).coerceIn(minVal, maxVal)

internal fun formatStepperDisplayValue(value: Double, isInt: Boolean): String =
    if (isInt || value % 1.0 == 0.0) {
        round(value).toLong().toString()
    } else {
        String.format(java.util.Locale.US, "%.2f", value).trimEnd('0').trimEnd('.')
    }

internal fun normalizeAssetRelativePath(src: String): String =
    src.trim().trimStart('/', '.').trimStart('/')

internal fun sanitizeDrawableResourceName(src: String): String =
    File(src).nameWithoutExtension.lowercase().replace(Regex("[^a-z0-9_]"), "_")

internal fun computeSliderSteps(minVal: Float, maxVal: Float, stepVal: Float): Int =
    if (stepVal > 0f && maxVal > minVal) {
        (((maxVal - minVal) / stepVal).toInt() - 1).coerceAtLeast(0)
    } else {
        0
    }

internal fun snapSliderValue(raw: Float, minVal: Float, maxVal: Float, stepVal: Float): Float {
    val clamped = raw.coerceIn(minVal, maxVal)
    if (stepVal <= 0f) return clamped
    val snapped = minVal + round((clamped - minVal) / stepVal) * stepVal
    return snapped.coerceIn(minVal, maxVal)
}

internal fun parseIsoDateToUtcMillis(iso: String?): Long? {
    if (iso.isNullOrBlank()) return null
    return runCatching {
        LocalDate.parse(iso.trim()).atStartOfDay(ZoneOffset.UTC).toInstant().toEpochMilli()
    }.getOrNull()
}

internal fun formatUtcMillisToIsoDate(utcMillis: Long): String =
    Instant.ofEpochMilli(utcMillis).atZone(ZoneOffset.UTC).toLocalDate().toString()

internal fun isUtcDateMillisInRange(utcMillis: Long, minMillis: Long?, maxMillis: Long?): Boolean =
    (minMillis == null || utcMillis >= minMillis) && (maxMillis == null || utcMillis <= maxMillis)

private fun isIntBoundState(uiState: RefinelUiState, stateName: String?): Boolean {
    if (stateName == null) return false
    val snap = uiState.snapshot ?: return false
    val v = snap.state[stateName] ?: snap.sharedState[stateName]
    return v is RuntimeValue.IntVal
}

@Composable
private fun Modifier.refinelShadow(
    props: Map<String, ResolvedPropValue>,
    isDark: Boolean,
    radii: RefinelCornerRadii,
    transitionSpec: RefinelTransitionSpec? = null,
): Modifier {
    val hasStructuredShadow = props.containsKey("shadow-color") ||
        props.containsKey("shadow-x") ||
        props.containsKey("shadow-y") ||
        props.containsKey("shadow-blur") ||
        props.containsKey("shadow-spread")
    if (hasStructuredShadow) {
        val rawColor = colorValue(props["shadow-color"], isDark)
            ?: numberValue(props["shadow"])?.let { strength ->
                val alpha = (strength / 100.0).coerceIn(0.0, 1.0)
                Color.Black.copy(alpha = alpha.toFloat())
            }
            ?: Color.Black.copy(alpha = 0.20f)
        val color = animateRefinelColor(rawColor, transitionSpec, "shadow-color")
        val offsetX = animateRefinelDp((numberValue(props["shadow-x"]) ?: 0.0).dp, transitionSpec, "shadow-x")
        val offsetY = animateRefinelDp((numberValue(props["shadow-y"]) ?: 4.0).dp, transitionSpec, "shadow-y")
        val blurRadius = animateRefinelDp((numberValue(props["shadow-blur"]) ?: 12.0).coerceAtLeast(0.0).dp, transitionSpec, "shadow-blur")
        val spread = animateRefinelDp((numberValue(props["shadow-spread"]) ?: 0.0).dp, transitionSpec, "shadow-spread")
        return this.refinelDropShadow(
            color = color,
            offsetX = offsetX,
            offsetY = offsetY,
            blurRadius = blurRadius,
            spread = spread,
            topStart = radii.topStart.dp,
            topEnd = radii.topEnd.dp,
            bottomEnd = radii.bottomEnd.dp,
            bottomStart = radii.bottomStart.dp,
        )
    }
    val strength = numberValue(props["shadow"]) ?: return this
    val alpha = (strength / 100.0).coerceIn(0.0, 1.0)
    if (alpha <= 0.0) return this
    val elevation = (4.0 + alpha * 12.0).dp
    return this.shadow(
        elevation = elevation,
        shape = radii.toShape(),
        clip = false,
        ambientColor = Color.Black.copy(alpha = alpha.toFloat()),
        spotColor = Color.Black.copy(alpha = alpha.toFloat()),
    )
}

private fun Modifier.refinelDropShadow(
    color: Color,
    offsetX: Dp,
    offsetY: Dp,
    blurRadius: Dp,
    spread: Dp = 0.dp,
    topStart: Dp,
    topEnd: Dp,
    bottomEnd: Dp,
    bottomStart: Dp,
): Modifier {
    if (color.alpha <= 0f) return this
    return this.drawBehind {
        val dx = offsetX.toPx()
        val dy = offsetY.toPx()
        val blurPx = blurRadius.toPx().coerceAtLeast(0f)
        val s = spread.toPx()
        val shadowW = size.width + s * 2f
        val shadowH = size.height + s * 2f
        if (shadowW <= 0f || shadowH <= 0f) return@drawBehind
        val ts = (topStart.toPx().coerceAtLeast(0f) + s).coerceAtLeast(0f)
        val te = (topEnd.toPx().coerceAtLeast(0f) + s).coerceAtLeast(0f)
        val be = (bottomEnd.toPx().coerceAtLeast(0f) + s).coerceAtLeast(0f)
        val bs = (bottomStart.toPx().coerceAtLeast(0f) + s).coerceAtLeast(0f)
        val isRtl = layoutDirection == LayoutDirection.Rtl
        val tl = if (isRtl) te else ts
        val tr = if (isRtl) ts else te
        val br = if (isRtl) bs else be
        val bl = if (isRtl) be else bs
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            drawIntoCanvas { canvas ->
                val paint = Paint()
                val fwPaint = paint.asFrameworkPaint().apply {
                    isAntiAlias = true
                    this.color = color.toArgb()
                    if (blurPx > 0.5f) {
                        maskFilter = BlurMaskFilter(blurPx, BlurMaskFilter.Blur.NORMAL)
                    }
                }
                val radiiArr = floatArrayOf(tl, tl, tr, tr, br, br, bl, bl)
                val nativePath = android.graphics.Path().apply {
                    addRoundRect(
                        RectF(dx - s, dy - s, size.width + dx + s, size.height + dy + s),
                        radiiArr,
                        android.graphics.Path.Direction.CW,
                    )
                }
                canvas.nativeCanvas.drawPath(nativePath, fwPaint)
            }
        } else {
            // API 26-27 hardware-safe 4-layer feathered fallback
            val layers = if (blurPx > 0.5f) 4 else 1
            for (i in layers downTo 1) {
                val frac = i.toFloat() / layers.toFloat()
                val layerSpread = blurPx * frac * 0.6f
                val totalW = shadowW + layerSpread * 2f
                val totalH = shadowH + layerSpread * 2f
                if (totalW <= 0f || totalH <= 0f) continue
                val layerAlpha = (color.alpha / (layers * 1.4f)) * (1.2f - frac * 0.6f)
                val layerColor = color.copy(alpha = layerAlpha.coerceIn(0f, 1f))
                val shape = RoundedCornerShape(
                    topStart = (ts + layerSpread).coerceAtLeast(0f),
                    topEnd = (te + layerSpread).coerceAtLeast(0f),
                    bottomEnd = (be + layerSpread).coerceAtLeast(0f),
                    bottomStart = (bs + layerSpread).coerceAtLeast(0f),
                )
                val outline = shape.createOutline(
                    Size(totalW, totalH),
                    layoutDirection,
                    this,
                )
                translate(dx - s - layerSpread, dy - s - layerSpread) {
                    drawOutline(outline = outline, color = layerColor)
                }
            }
        }
    }
}

private fun flattenGridChildren(children: List<RenderNode>): List<RenderNode> {
    val result = mutableListOf<RenderNode>()
    for (child in children) {
        if (isOverlayNode(child)) continue
        if (child.kind == "if" || child.kind == "for") {
            result.addAll(flattenGridChildren(child.children))
        } else {
            result.add(child)
        }
    }
    return result
}

@Composable
private fun RefinelDevGrid(
    columns: Int,
    columnGap: Dp = 0.dp,
    rowGap: Dp = 0.dp,
    horizontalAlignment: Int = 0,
    verticalAlignment: Int = 0,
    modifier: Modifier = Modifier,
    content: @Composable () -> Unit,
) {
    val cols = columns.coerceAtLeast(1)
    Layout(content = content, modifier = modifier) { measurables, constraints ->
        val colGapPx = columnGap.roundToPx().coerceAtLeast(0)
        val rowGapPx = rowGap.roundToPx().coerceAtLeast(0)
        val totalWidth = if (constraints.hasBoundedWidth) constraints.maxWidth else constraints.minWidth
        val colWidth = if (totalWidth > 0) {
            ((totalWidth - colGapPx * (cols - 1)) / cols).coerceAtLeast(0)
        } else {
            0
        }
        val cellConstraints = if (constraints.hasBoundedWidth) {
            Constraints(
                minWidth = 0,
                maxWidth = colWidth,
                minHeight = 0,
                maxHeight = Constraints.Infinity,
            )
        } else {
            constraints.copy(minWidth = 0, minHeight = 0)
        }
        val placeables = measurables.map { it.measure(cellConstraints) }
        val rowCount = if (placeables.isEmpty()) 0 else (placeables.size + cols - 1) / cols
        val rowHeights = IntArray(rowCount)
        for (i in placeables.indices) {
            val r = i / cols
            if (placeables[i].height > rowHeights[r]) {
                rowHeights[r] = placeables[i].height
            }
        }
        val contentHeight = rowHeights.sum() + if (rowCount > 1) rowGapPx * (rowCount - 1) else 0
        val layoutWidth = if (constraints.hasBoundedWidth) {
            totalWidth.coerceIn(constraints.minWidth, constraints.maxWidth)
        } else {
            val maxCellW = placeables.maxOfOrNull { it.width } ?: 0
            (maxCellW * cols + colGapPx * (cols - 1)).coerceIn(constraints.minWidth, constraints.maxWidth)
        }
        val layoutHeight = contentHeight.coerceIn(constraints.minHeight, constraints.maxHeight)
        val effectiveColW = ((layoutWidth - colGapPx * (cols - 1)) / cols).coerceAtLeast(0)
        layout(layoutWidth, layoutHeight) {
            var y = 0
            for (r in 0 until rowCount) {
                val rowH = rowHeights[r]
                for (c in 0 until cols) {
                    val idx = r * cols + c
                    if (idx >= placeables.size) break
                    val p = placeables[idx]
                    val cellX = c * (effectiveColW + colGapPx)
                    val dx = when (horizontalAlignment) {
                        1 -> ((effectiveColW - p.width) / 2).coerceAtLeast(0)
                        2 -> (effectiveColW - p.width).coerceAtLeast(0)
                        else -> 0
                    }
                    val dy = when (verticalAlignment) {
                        1 -> ((rowH - p.height) / 2).coerceAtLeast(0)
                        2 -> (rowH - p.height).coerceAtLeast(0)
                        else -> 0
                    }
                    p.placeRelative(cellX + dx, y + dy)
                }
                y += rowH + rowGapPx
            }
        }
    }
}

private fun Modifier.refinelPercentConstraints(
    minWidthFraction: Float?,
    maxWidthFraction: Float?,
    minHeightFraction: Float?,
    maxHeightFraction: Float?,
): Modifier {
    if (minWidthFraction == null && maxWidthFraction == null && minHeightFraction == null && maxHeightFraction == null) {
        return this
    }
    return this.layout { measurable, constraints ->
        val minW = if (minWidthFraction != null && constraints.hasBoundedWidth) {
            (constraints.maxWidth * minWidthFraction).toInt().coerceIn(constraints.minWidth, constraints.maxWidth)
        } else {
            constraints.minWidth
        }
        val maxW = if (maxWidthFraction != null && constraints.hasBoundedWidth) {
            (constraints.maxWidth * maxWidthFraction).toInt().coerceIn(minW, constraints.maxWidth)
        } else {
            constraints.maxWidth
        }
        val minH = if (minHeightFraction != null && constraints.hasBoundedHeight) {
            (constraints.maxHeight * minHeightFraction).toInt().coerceIn(constraints.minHeight, constraints.maxHeight)
        } else {
            constraints.minHeight
        }
        val maxH = if (maxHeightFraction != null && constraints.hasBoundedHeight) {
            (constraints.maxHeight * maxHeightFraction).toInt().coerceIn(minH, constraints.maxHeight)
        } else {
            constraints.maxHeight
        }
        val placeable = measurable.measure(
            Constraints(minWidth = minW, maxWidth = maxW, minHeight = minH, maxHeight = maxH)
        )
        layout(placeable.width, placeable.height) {
            placeable.placeRelative(0, 0)
        }
    }
}

private fun Modifier.applySizeModifiers(
    props: Map<String, ResolvedPropValue>,
    isRoot: Boolean,
    defaultFillWidth: Boolean = false,
    parentFlexScope: RefinelFlexScope? = null,
): Modifier {
    if (isRoot) return this.fillMaxSize()
    var modifier = this
    val minW = numberValue(props["min-width"])
    val maxW = numberValue(props["max-width"])
    val minH = numberValue(props["min-height"])
    val maxH = numberValue(props["max-height"])
    if (minW != null || maxW != null) {
        modifier = modifier.widthIn(
            min = minW?.dp ?: Dp.Unspecified,
            max = maxW?.dp ?: Dp.Unspecified,
        )
    }
    if (minH != null || maxH != null) {
        modifier = modifier.heightIn(
            min = minH?.dp ?: Dp.Unspecified,
            max = maxH?.dp ?: Dp.Unspecified,
        )
    }
    val minWPct = percentValue(props["min-width"])?.let { (it / 100.0).coerceIn(0.0, 1.0).toFloat() }
    val maxWPct = percentValue(props["max-width"])?.let { (it / 100.0).coerceIn(0.0, 1.0).toFloat() }
    val minHPct = percentValue(props["min-height"])?.let { (it / 100.0).coerceIn(0.0, 1.0).toFloat() }
    val maxHPct = percentValue(props["max-height"])?.let { (it / 100.0).coerceIn(0.0, 1.0).toFloat() }
    modifier = modifier.refinelPercentConstraints(minWPct, maxWPct, minHPct, maxHPct)

    val width = numberValue(props["width"])
    val height = numberValue(props["height"])
    val widthPercent = percentValue(props["width"])
    val heightPercent = percentValue(props["height"])
    val widthFill = keywordValue(props["width"])?.equals("fill", ignoreCase = true) == true
    val heightFill = keywordValue(props["height"])?.equals("fill", ignoreCase = true) == true
    if (widthFill || (defaultFillWidth && width == null && widthPercent == null)) {
        modifier = if (parentFlexScope is RefinelFlexScope.Row) {
            with(parentFlexScope.scope) { modifier.weight(1f) }
        } else {
            modifier.fillMaxWidth()
        }
    } else if (widthPercent != null) {
        modifier = modifier.fillMaxWidth((widthPercent / 100.0).coerceIn(0.0, 1.0).toFloat())
    } else if (width != null) {
        modifier = modifier.width(width.dp)
    }
    if (heightFill) {
        modifier = if (parentFlexScope is RefinelFlexScope.Column) {
            with(parentFlexScope.scope) { modifier.weight(1f) }
        } else {
            modifier.fillMaxHeight()
        }
    } else if (heightPercent != null) {
        modifier = modifier.fillMaxHeight((heightPercent / 100.0).coerceIn(0.0, 1.0).toFloat())
    } else if (height != null) {
        modifier = modifier.height(height.dp)
    }
    val aspectRatio = numberValue(props["aspect-ratio"])
    if (aspectRatio != null && aspectRatio.isFinite() && aspectRatio > 0.0) {
        modifier = modifier.aspectRatio(aspectRatio.toFloat())
    }
    return modifier
}

@Composable
private fun buildPullToRefreshOuterModifier(
    props: Map<String, ResolvedPropValue>,
    isRoot: Boolean,
    replayKey: Int,
    parentFlexScope: RefinelFlexScope?,
    defaultFillWidth: Boolean,
): Modifier {
    var modifier = Modifier
        .applyFlexWeight(props, parentFlexScope)
        .refinelZIndex(props)
        .refinelMotion(props, replayKey)
        .applySizeModifiers(props, isRoot, defaultFillWidth, parentFlexScope)
    val marginEdges = resolvedMarginEdges(props)
    if (marginEdges.anyPositive) {
        modifier = modifier.padding(
            start = marginEdges.left.dp,
            top = marginEdges.top.dp,
            end = marginEdges.right.dp,
            bottom = marginEdges.bottom.dp,
        )
    }
    return modifier
}

@Composable
private fun buildContainerModifier(
    props: Map<String, ResolvedPropValue>,
    isRoot: Boolean,
    isDark: Boolean,
    nodeId: String,
    replayKey: Int,
    onInvokeAction: (String, List<RuntimeValue>) -> Unit = { _, _ -> },
    defaultFillWidth: Boolean = false,
    applyScroll: Boolean = true,
    parentFlexScope: RefinelFlexScope? = null,
    applyOuterLayout: Boolean = true,
    fillParentInPullRefresh: Boolean = false,
    sourceId: String = nodeId,
    hasTapTrigger: Boolean = false,
    onInvokeEvent: (String, String) -> Unit = { _, _ -> },
): Modifier {
    val transitionSpec = resolveTransitionSpec(props)
    val radii = animatedCornerRadii(props, transitionSpec = transitionSpec)
    val shape = radii.toShape()
    val hasCorners = hasAnyCornerRadius(props)
    val shouldClip = boolValue(props["clip"]) ?: false
    val marginEdges = resolvedMarginEdges(props)
    var modifier: Modifier = Modifier
    if (applyOuterLayout && marginEdges.anyPositive) {
        modifier = modifier.padding(
            start = marginEdges.left.dp,
            top = marginEdges.top.dp,
            end = marginEdges.right.dp,
            bottom = marginEdges.bottom.dp,
        )
    }
    modifier = if (applyOuterLayout) {
        modifier
            .applyFlexWeight(props, parentFlexScope)
            .refinelZIndex(props)
            .refinelMotion(props, replayKey)
            .applySizeModifiers(props, isRoot, defaultFillWidth, parentFlexScope)
    } else {
        modifier.then(if (fillParentInPullRefresh) Modifier.fillMaxSize() else Modifier.fillMaxWidth())
    }
    modifier = modifier
        .refinelOffset(props, transitionSpec)
        .refinelShadow(props, isDark, radii, transitionSpec)
    if (shouldClip) {
        modifier = modifier.clip(shape)
    }
    modifier = modifier.refinelBackground(props, isDark, transitionSpec, shape = if (hasCorners && !shouldClip) shape else null)
    modifier = modifier.refinelBorder(props, isDark, radii, transitionSpec)
    modifier = modifier.refinelGestureClickable(
        props = props,
        onInvokeAction = onInvokeAction,
        sourceId = sourceId,
        hasTapTrigger = hasTapTrigger,
        onInvokeEvent = onInvokeEvent,
    )
    if (applyScroll) {
        when (resolveScrollAxis(props["scroll"])) {
            "vertical", "y" -> modifier = modifier.verticalScroll(rememberScrollState())
            "horizontal", "x" -> modifier = modifier.horizontalScroll(rememberScrollState())
            "both", "xy" -> modifier = modifier.verticalScroll(rememberScrollState()).horizontalScroll(rememberScrollState())
        }
    }
    modifier = modifier.refinelSafeAreaPadding(props, isRoot)
    val padEdges = resolvedPaddingEdges(props)
    modifier = modifier
        .refinelVisualEffects(props, transitionSpec)
        .refinelAccessibility(props)
        .testTag(nodeId)
    if (padEdges.anyPositive) {
        modifier = modifier.padding(
            start = padEdges.left.dp,
            top = padEdges.top.dp,
            end = padEdges.right.dp,
            bottom = padEdges.bottom.dp,
        )
    }
    return modifier
}

@Composable
private fun buildLeafModifier(
    props: Map<String, ResolvedPropValue>,
    isRoot: Boolean,
    isDark: Boolean,
    nodeId: String,
    replayKey: Int,
    defaultHorizontalPadding: Dp?,
    defaultVerticalPadding: Dp?,
    alwaysClip: Boolean,
    parentFlexScope: RefinelFlexScope? = null,
    clickableEnabled: Boolean = true,
    onClick: (() -> Unit)? = null,
): Modifier {
    val transitionSpec = resolveTransitionSpec(props)
    val radii = animatedCornerRadii(props, transitionSpec = transitionSpec)
    val shape = radii.toShape()
    val hasCorners = hasAnyCornerRadius(props)
    val shouldClip = boolValue(props["clip"]) ?: alwaysClip
    val marginEdges = resolvedMarginEdges(props)
    var modifier: Modifier = Modifier
    if (marginEdges.anyPositive) {
        modifier = modifier.padding(
            start = marginEdges.left.dp,
            top = marginEdges.top.dp,
            end = marginEdges.right.dp,
            bottom = marginEdges.bottom.dp,
        )
    }
    modifier = modifier
        .applyFlexWeight(props, parentFlexScope)
        .refinelZIndex(props)
        .refinelMotion(props, replayKey)
        .applySizeModifiers(props, isRoot, parentFlexScope = parentFlexScope)
        .refinelOffset(props, transitionSpec)
        .refinelShadow(props, isDark, radii, transitionSpec)
    if (shouldClip) {
        modifier = modifier.clip(shape)
    }
    modifier = modifier.refinelBackground(props, isDark, transitionSpec, shape = if (hasCorners && !shouldClip) shape else null)
    modifier = modifier.refinelBorder(props, isDark, radii, transitionSpec)
    modifier = modifier.refinelSafeAreaPadding(props, isRoot)
    val padEdges = resolvedPaddingEdges(
        props = props,
        defaultH = defaultHorizontalPadding?.value?.toDouble() ?: 0.0,
        defaultV = defaultVerticalPadding?.value?.toDouble() ?: 0.0,
    )
    if (onClick != null) {
        modifier = modifier.clickable(enabled = clickableEnabled) { onClick() }
    }
    modifier = modifier
        .refinelVisualEffects(props, transitionSpec)
        .refinelAccessibility(props)
        .testTag(nodeId)
    if (padEdges.anyPositive) {
        modifier = modifier.padding(
            start = padEdges.left.dp,
            top = padEdges.top.dp,
            end = padEdges.right.dp,
            bottom = padEdges.bottom.dp,
        )
    }
    return modifier
}

private fun Modifier.refinelZIndex(props: Map<String, ResolvedPropValue>): Modifier {
    val z = numberValue(props["z-index"]) ?: return this
    return if (z.isFinite()) this.zIndex(z.toFloat()) else this
}

@OptIn(ExperimentalFoundationApi::class)
private fun Modifier.refinelGestureClickable(
    props: Map<String, ResolvedPropValue>,
    onInvokeAction: (String, List<RuntimeValue>) -> Unit,
    sourceId: String = "",
    hasTapTrigger: Boolean = false,
    onInvokeEvent: (String, String) -> Unit = { _, _ -> },
): Modifier {
    val tapAction = actionValue(props["on-tap"])
    val doubleTapAction = actionValue(props["on-double-tap"])
    val longPressAction = actionValue(props["on-long-press"])
    return when {
        doubleTapAction != null || longPressAction != null -> this.combinedClickable(
            onClick = {
                if (tapAction != null) {
                    onInvokeAction(tapAction.name, tapAction.args)
                }
                if (hasTapTrigger) {
                    onInvokeEvent("tap", sourceId)
                }
            },
            onDoubleClick = doubleTapAction?.let { act ->
                { onInvokeAction(act.name, act.args) }
            },
            onLongClick = longPressAction?.let { act ->
                { onInvokeAction(act.name, act.args) }
            },
        )
        tapAction != null || hasTapTrigger -> this.clickable {
            if (tapAction != null) {
                onInvokeAction(tapAction.name, tapAction.args)
            }
            if (hasTapTrigger) {
                onInvokeEvent("tap", sourceId)
            }
        }
        else -> this
    }
}

private fun Modifier.refinelAccessibility(props: Map<String, ResolvedPropValue>): Modifier {
    val hidden = boolValue(props["a11y-hidden"]) == true
    if (hidden) {
        return this.clearAndSetSemantics {}
    }
    val label = stringValue(props["a11y-label"])
    val roleKw = keywordValue(props["a11y-role"])?.lowercase()
    if (label == null && roleKw == null) return this
    return this.semantics {
        if (label != null) {
            contentDescription = label
        }
        when (roleKw) {
            "header" -> heading()
            "button" -> role = Role.Button
            "image" -> role = Role.Image
        }
    }
}

private fun stringValue(value: ResolvedPropValue?): String? = when (value) {
    is ResolvedPropValue.Str -> value.value
    is ResolvedPropValue.Number -> value.value.toString()
    is ResolvedPropValue.Percent -> "${value.value}%"
    is ResolvedPropValue.Bool -> value.value.toString()
    is ResolvedPropValue.Keyword -> value.value
    is ResolvedPropValue.StateBind -> value.value
    is ResolvedPropValue.Icon -> value.name
    is ResolvedPropValue.Asset -> value.path
    is ResolvedPropValue.StringList -> value.values.joinToString(", ")
    is ResolvedPropValue.Color,
    is ResolvedPropValue.LinearGradient,
    is ResolvedPropValue.RadialGradient,
    is ResolvedPropValue.Action,
    null -> null
}

private fun numberValue(value: ResolvedPropValue?): Double? =
    (value as? ResolvedPropValue.Number)?.value

private fun boolValue(value: ResolvedPropValue?): Boolean? =
    (value as? ResolvedPropValue.Bool)?.value

private fun percentValue(value: ResolvedPropValue?): Double? =
    (value as? ResolvedPropValue.Percent)?.value

private fun keywordValue(value: ResolvedPropValue?): String? = when (value) {
    is ResolvedPropValue.Keyword -> RefinelTypography.normalizeKeyword(value.value)
    is ResolvedPropValue.Str -> RefinelTypography.normalizeKeyword(value.value)
    else -> null
}

private data class RefinelTextWrapSpec(
    val softWrap: Boolean,
    val maxLines: Int,
    val overflow: TextOverflow,
)

private fun textWrapSpec(value: ResolvedPropValue?): RefinelTextWrapSpec {
    val keyword = when (value) {
        is ResolvedPropValue.Keyword -> RefinelTypography.normalizeKeyword(value.value)
        is ResolvedPropValue.Str -> RefinelTypography.normalizeKeyword(value.value)
        is ResolvedPropValue.Bool -> if (value.value) "wrap" else "nowrap"
        else -> null
    }?.lowercase()
    return when (keyword) {
        "nowrap" -> RefinelTextWrapSpec(false, 1, TextOverflow.Clip)
        "ellipsis" -> RefinelTextWrapSpec(false, 1, TextOverflow.Ellipsis)
        else -> RefinelTextWrapSpec(true, Int.MAX_VALUE, TextOverflow.Clip)
    }
}

private data class AlignAnchor(val horizontal: Int, val vertical: Int)

private fun alignAnchor(keyword: String?): AlignAnchor = when (keyword?.lowercase()) {
    "center" -> AlignAnchor(1, 1)
    "leading", "left" -> AlignAnchor(0, 1)
    "trailing", "right" -> AlignAnchor(2, 1)
    "top" -> AlignAnchor(1, 0)
    "bottom" -> AlignAnchor(1, 2)
    "top-leading", "left-top" -> AlignAnchor(0, 0)
    "top-trailing", "right-top" -> AlignAnchor(2, 0)
    "bottom-leading", "left-bottom" -> AlignAnchor(0, 2)
    "bottom-trailing", "right-bottom" -> AlignAnchor(2, 2)
    else -> AlignAnchor(0, 0)
}

private fun colorValue(value: ResolvedPropValue?, isDark: Boolean): Color? = when (value) {
    is ResolvedPropValue.Color -> parseRefinelHexColor(if (isDark) value.dark else value.light)
    is ResolvedPropValue.Str -> parseRefinelHexColor(value.value)
    else -> null
}

private fun hasAnyCornerRadius(props: Map<String, ResolvedPropValue>): Boolean =
    listOf(
        "radius",
        "radius-top",
        "radius-bottom",
        "radius-top-left",
        "radius-top-right",
        "radius-bottom-right",
        "radius-bottom-left",
    ).any { numberValue(props[it]) != null }

internal data class RefinelCornerRadii(
    val topStart: Double,
    val topEnd: Double,
    val bottomEnd: Double,
    val bottomStart: Double,
) {
    fun toShape(): RoundedCornerShape = RoundedCornerShape(
        topStart = topStart.dp,
        topEnd = topEnd.dp,
        bottomEnd = bottomEnd.dp,
        bottomStart = bottomStart.dp,
    )
}

private fun resolvedCornerRadii(
    props: Map<String, ResolvedPropValue>,
    defaultRadius: Double = 0.0,
): RefinelCornerRadii {
    val base = numberValue(props["radius"]) ?: defaultRadius
    val top = numberValue(props["radius-top"]) ?: base
    val bottom = numberValue(props["radius-bottom"]) ?: base
    return RefinelCornerRadii(
        topStart = (numberValue(props["radius-top-left"]) ?: top).coerceAtLeast(0.0),
        topEnd = (numberValue(props["radius-top-right"]) ?: top).coerceAtLeast(0.0),
        bottomEnd = (numberValue(props["radius-bottom-right"]) ?: bottom).coerceAtLeast(0.0),
        bottomStart = (numberValue(props["radius-bottom-left"]) ?: bottom).coerceAtLeast(0.0),
    )
}

private fun hasUnevenCornerRadius(props: Map<String, ResolvedPropValue>): Boolean =
    listOf(
        "radius-top",
        "radius-bottom",
        "radius-top-left",
        "radius-top-right",
        "radius-bottom-right",
        "radius-bottom-left",
    ).any { numberValue(props[it]) != null }

@Composable
private fun animatedCornerRadii(
    props: Map<String, ResolvedPropValue>,
    defaultRadius: Double = 0.0,
    transitionSpec: RefinelTransitionSpec? = null,
): RefinelCornerRadii {
    val raw = resolvedCornerRadii(props, defaultRadius)
    if (transitionSpec == null) return raw
    return RefinelCornerRadii(
        topStart = animateRefinelDp(raw.topStart.dp, transitionSpec, "radius-top-left").value.toDouble(),
        topEnd = animateRefinelDp(raw.topEnd.dp, transitionSpec, "radius-top-right").value.toDouble(),
        bottomEnd = animateRefinelDp(raw.bottomEnd.dp, transitionSpec, "radius-bottom-right").value.toDouble(),
        bottomStart = animateRefinelDp(raw.bottomStart.dp, transitionSpec, "radius-bottom-left").value.toDouble(),
    )
}

@Composable
private fun Modifier.refinelBackground(
    props: Map<String, ResolvedPropValue>,
    isDark: Boolean,
    transitionSpec: RefinelTransitionSpec? = null,
    shape: Shape? = null,
): Modifier {
    var out = this
    val backdropBlur = numberValue(props["backdrop-blur"]) ?: 0.0
    if (backdropBlur > 0.0) {
        val tint = if (isDark) Color.White.copy(alpha = 0.14f) else Color.White.copy(alpha = 0.45f)
        out = if (shape != null) out.background(tint, shape) else out.background(tint)
    }
    return when (val bg = props["bg"]) {
        is ResolvedPropValue.LinearGradient -> {
            if (bg.stops.size < 2) return out
            val rad = bg.angle * PI / 180.0
            val dx = sin(rad)
            val dy = -cos(rad)
            val sx = (0.5 - 0.5 * dx).coerceIn(0.0, 1.0).toFloat()
            val sy = (0.5 - 0.5 * dy).coerceIn(0.0, 1.0).toFloat()
            val ex = (0.5 + 0.5 * dx).coerceIn(0.0, 1.0).toFloat()
            val ey = (0.5 + 0.5 * dy).coerceIn(0.0, 1.0).toFloat()
            val stops = bg.stops.map { stop ->
                val hex = if (isDark) stop.dark else stop.light
                stop.position.toFloat() to (parseRefinelHexColor(hex) ?: Color.Transparent)
            }.toTypedArray()
            out.drawBehind {
                val brush = Brush.linearGradient(
                    colorStops = stops,
                    start = Offset(size.width * sx, size.height * sy),
                    end = Offset(size.width * ex, size.height * ey),
                )
                if (shape != null) {
                    drawOutline(
                        outline = shape.createOutline(size, layoutDirection, this),
                        brush = brush,
                    )
                } else {
                    drawRect(brush = brush)
                }
            }
        }
        is ResolvedPropValue.RadialGradient -> {
            if (bg.stops.size < 2) return out
            val stops = bg.stops.map { stop ->
                val hex = if (isDark) stop.dark else stop.light
                stop.position.toFloat() to (parseRefinelHexColor(hex) ?: Color.Transparent)
            }.toTypedArray()
            out.drawBehind {
                val brush = Brush.radialGradient(
                    colorStops = stops,
                )
                if (shape != null) {
                    drawOutline(
                        outline = shape.createOutline(size, layoutDirection, this),
                        brush = brush,
                    )
                } else {
                    drawRect(brush = brush)
                }
            }
        }
        else -> {
            val c = colorValue(bg, isDark)
            if (c != null) {
                val animated = animateRefinelColor(c, transitionSpec, "bg")
                if (shape != null) out.background(animated, shape) else out.background(animated)
            } else {
                out
            }
        }
    }
}

private fun borderDashSpecPx(
    borderStyle: String,
    strokeWidthPx: Float,
    density: Density,
): Pair<StrokeCap, FloatArray> = with(density) {
    when (borderStyle) {
        "dotted" -> StrokeCap.Round to floatArrayOf(
            0.01f,
            maxOf(strokeWidthPx * 2.5f, 4.dp.toPx()),
        )
        else -> StrokeCap.Butt to floatArrayOf(
            maxOf(strokeWidthPx * 4f, 6.dp.toPx()),
            maxOf(strokeWidthPx * 3f, 4.dp.toPx()),
        )
    }
}

@Composable
private fun Modifier.refinelBorder(
    props: Map<String, ResolvedPropValue>,
    isDark: Boolean,
    radii: RefinelCornerRadii,
    transitionSpec: RefinelTransitionSpec? = null,
): Modifier {
    val base = numberValue(props["border"]) ?: 0.0
    val top = numberValue(props["border-top"]) ?: base
    val right = numberValue(props["border-right"]) ?: base
    val bottom = numberValue(props["border-bottom"]) ?: base
    val left = numberValue(props["border-left"]) ?: base
    if (top <= 0.0 && right <= 0.0 && bottom <= 0.0 && left <= 0.0) return this
    val defaultColor = if (isDark) Color(0xFFF8FAFC) else Color(0xFF0F172A)
    val rawColor = colorValue(props["border-color"], isDark) ?: defaultColor
    val color = animateRefinelColor(rawColor, transitionSpec, "border-color")
    val borderStyle = keywordValue(props["border-style"])?.lowercase() ?: "solid"
    val isStyled = borderStyle == "dashed" || borderStyle == "dotted"

    if (top == right && top == bottom && top == left) {
        if (!isStyled) {
            return this.border(top.dp, color, radii.toShape())
        }
        return this.drawWithContent {
            drawContent()
            val w = top.dp.toPx()
            val half = w / 2f
            if (w > 0f && size.width > w && size.height > w) {
                val insetShape = RoundedCornerShape(
                    topStart = (radii.topStart.dp.toPx() - half).coerceAtLeast(0f),
                    topEnd = (radii.topEnd.dp.toPx() - half).coerceAtLeast(0f),
                    bottomEnd = (radii.bottomEnd.dp.toPx() - half).coerceAtLeast(0f),
                    bottomStart = (radii.bottomStart.dp.toPx() - half).coerceAtLeast(0f),
                )
                val outline = insetShape.createOutline(
                    Size(size.width - w, size.height - w),
                    layoutDirection,
                    this,
                )
                val (cap, intervals) = borderDashSpecPx(borderStyle, w, this)
                translate(half, half) {
                    drawOutline(
                        outline = outline,
                        color = color,
                        style = Stroke(
                            width = w,
                            cap = cap,
                            pathEffect = PathEffect.dashPathEffect(intervals, 0f),
                        ),
                    )
                }
            }
        }
    }
    return this.drawWithContent {
        drawContent()
        val t = top.dp.toPx()
        val r = right.dp.toPx()
        val b = bottom.dp.toPx()
        val l = left.dp.toPx()
        fun drawEdge(start: Offset, end: Offset, w: Float) {
            if (w <= 0f) return
            if (isStyled) {
                val (cap, intervals) = borderDashSpecPx(borderStyle, w, this)
                drawLine(
                    color = color,
                    start = start,
                    end = end,
                    strokeWidth = w,
                    cap = cap,
                    pathEffect = PathEffect.dashPathEffect(intervals, 0f),
                )
            } else {
                drawLine(color, start, end, strokeWidth = w)
            }
        }
        drawEdge(Offset(0f, t / 2f), Offset(size.width, t / 2f), t)
        drawEdge(Offset(0f, size.height - b / 2f), Offset(size.width, size.height - b / 2f), b)
        drawEdge(Offset(l / 2f, 0f), Offset(l / 2f, size.height), l)
        drawEdge(Offset(size.width - r / 2f, 0f), Offset(size.width - r / 2f, size.height), r)
    }
}

@Composable
private fun Modifier.refinelVisualEffects(
    props: Map<String, ResolvedPropValue>,
    transitionSpec: RefinelTransitionSpec? = null,
): Modifier {
    var out = this
    val blurVal = numberValue(props["blur"]) ?: 0.0
    if (blurVal > 0.0) {
        out = out.blur(blurVal.dp)
    }
    val rawOpacity = when (val v = props["opacity"]) {
        is ResolvedPropValue.Number -> v.value.coerceIn(0.0, 1.0).toFloat()
        is ResolvedPropValue.Percent -> (v.value / 100.0).coerceIn(0.0, 1.0).toFloat()
        else -> 1f
    }
    val rawScale = when (val v = props["scale"]) {
        is ResolvedPropValue.Number -> v.value.coerceAtLeast(0.0).toFloat()
        is ResolvedPropValue.Percent -> (v.value / 100.0).coerceAtLeast(0.0).toFloat()
        else -> 1f
    }
    val rawRotate = numberValue(props["rotate"])?.toFloat() ?: 0f
    val opacityVal = animateRefinelFloat(rawOpacity, transitionSpec, "opacity")
    val scaleVal = animateRefinelFloat(rawScale, transitionSpec, "scale")
    val rotateVal = animateRefinelFloat(rawRotate, transitionSpec, "rotate")
    if (opacityVal != 1f || scaleVal != 1f || rotateVal != 0f) {
        out = out.graphicsLayer(
            alpha = opacityVal,
            scaleX = scaleVal,
            scaleY = scaleVal,
            rotationZ = rotateVal,
        )
    }
    return out
}

@Composable
private fun Modifier.refinelOffset(
    props: Map<String, ResolvedPropValue>,
    transitionSpec: RefinelTransitionSpec? = null,
): Modifier {
    val hasX = props.containsKey("offset-x")
    val hasY = props.containsKey("offset-y")
    if (!hasX && !hasY) return this
    val ox = animateRefinelDp((numberValue(props["offset-x"]) ?: 0.0).dp, transitionSpec, "offset-x")
    val oy = animateRefinelDp((numberValue(props["offset-y"]) ?: 0.0).dp, transitionSpec, "offset-y")
    return this.offset(x = ox, y = oy)
}

internal enum class RefinelSafeAreaMode {
    ALL_INSETS,
    IGNORE_ALL,
    IGNORE_TOP,
    IGNORE_BOTTOM,
    IGNORE_HORIZONTAL,
    IGNORE_VERTICAL,
}

internal fun resolveSafeAreaMode(prop: ResolvedPropValue?): RefinelSafeAreaMode = when (prop) {
    is ResolvedPropValue.Bool -> if (prop.value) RefinelSafeAreaMode.IGNORE_ALL else RefinelSafeAreaMode.ALL_INSETS
    is ResolvedPropValue.Keyword, is ResolvedPropValue.Str -> when (keywordValue(prop)?.lowercase()) {
        "all" -> RefinelSafeAreaMode.IGNORE_ALL
        "top" -> RefinelSafeAreaMode.IGNORE_TOP
        "bottom" -> RefinelSafeAreaMode.IGNORE_BOTTOM
        "horizontal" -> RefinelSafeAreaMode.IGNORE_HORIZONTAL
        "vertical" -> RefinelSafeAreaMode.IGNORE_VERTICAL
        else -> RefinelSafeAreaMode.ALL_INSETS
    }
    else -> RefinelSafeAreaMode.ALL_INSETS
}

@Composable
private fun Modifier.refinelSafeAreaPadding(
    props: Map<String, ResolvedPropValue>,
    isRoot: Boolean,
): Modifier {
    if (!isRoot) return this
    return when (resolveSafeAreaMode(props["ignores-safe-area"])) {
        RefinelSafeAreaMode.ALL_INSETS -> this.safeDrawingPadding()
        RefinelSafeAreaMode.IGNORE_ALL -> this
        RefinelSafeAreaMode.IGNORE_TOP -> this.windowInsetsPadding(
            WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom + WindowInsetsSides.Horizontal),
        )
        RefinelSafeAreaMode.IGNORE_BOTTOM -> this.windowInsetsPadding(
            WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal),
        )
        RefinelSafeAreaMode.IGNORE_HORIZONTAL -> this.windowInsetsPadding(
            WindowInsets.safeDrawing.only(WindowInsetsSides.Vertical),
        )
        RefinelSafeAreaMode.IGNORE_VERTICAL -> this.windowInsetsPadding(
            WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal),
        )
    }
}

internal data class RefinelTransitionSpec(
    val durationMs: Int,
    val bezier: RefinelCubicBezier,
) {
    val easing: CubicBezierEasing
        get() = CubicBezierEasing(
            bezier.x1.toFloat(),
            bezier.y1.toFloat(),
            bezier.x2.toFloat(),
            bezier.y2.toFloat(),
        )
}

internal fun resolveTransitionSpec(props: Map<String, ResolvedPropValue>): RefinelTransitionSpec? {
    val rawMs = numberValue(props["transition-duration"]) ?: return null
    if (!rawMs.isFinite() || rawMs <= 0.0) return null
    val durationMs = kotlin.math.round(rawMs).toInt().coerceAtLeast(1)
    val defaultBezier = RefinelAnimationEasing.EASE_OUT.bezier
    val bezier = when (val easingProp = props["transition-easing"]) {
        is ResolvedPropValue.Keyword -> {
            RefinelAnimationEasing.fromKeyword(easingProp.value)?.bezier ?: defaultBezier
        }
        is ResolvedPropValue.Str -> {
            RefinelAnimationEasing.fromKeyword(easingProp.value)?.bezier
                ?: runCatching { RefinelCubicBezier.parse(easingProp.value) }.getOrNull()
                ?: defaultBezier
        }
        else -> defaultBezier
    }
    return RefinelTransitionSpec(durationMs = durationMs, bezier = bezier)
}

@Composable
private fun animateRefinelColor(
    target: Color,
    spec: RefinelTransitionSpec?,
    label: String,
): Color {
    if (spec == null) return target
    return animateColorAsState(
        targetValue = target,
        animationSpec = tween(durationMillis = spec.durationMs, easing = spec.easing),
        label = label,
    ).value
}

@Composable
private fun animateRefinelFloat(
    target: Float,
    spec: RefinelTransitionSpec?,
    label: String,
): Float {
    if (spec == null) return target
    return animateFloatAsState(
        targetValue = target,
        animationSpec = tween(durationMillis = spec.durationMs, easing = spec.easing),
        label = label,
    ).value
}

@Composable
private fun animateRefinelDp(
    target: Dp,
    spec: RefinelTransitionSpec?,
    label: String,
): Dp {
    if (spec == null) return target
    return animateDpAsState(
        targetValue = target,
        animationSpec = tween(durationMillis = spec.durationMs, easing = spec.easing),
        label = label,
    ).value
}

internal fun refinelApplyTextTransform(text: String, mode: String): String {
    return when (mode.trim().trimStart(':').lowercase(java.util.Locale.ROOT)) {
        "uppercase" -> text.uppercase()
        "lowercase" -> text.lowercase()
        "capitalize" -> {
            val out = StringBuilder(text.length)
            var capitalizeNext = true
            var i = 0
            while (i < text.length) {
                val cp = text.codePointAt(i)
                val step = Character.charCount(cp)
                if (capitalizeNext && Character.isLetter(cp)) {
                    out.append(String(Character.toChars(cp)).uppercase())
                    capitalizeNext = false
                } else {
                    out.appendCodePoint(cp)
                    capitalizeNext = !Character.isLetterOrDigit(cp) && cp != '\''.code
                }
                i += step
            }
            out.toString()
        }
        else -> text
    }
}

internal fun applyTextTransform(
    text: String,
    props: Map<String, ResolvedPropValue>,
    fallbackProps: Map<String, ResolvedPropValue>? = null,
): String {
    val mode = keywordValue(props["text-transform"])
        ?: fallbackProps?.let { keywordValue(it["text-transform"]) }
        ?: return text
    return refinelApplyTextTransform(text, mode)
}

private class RefinelPathCursor(val data: String) {
    var pos = 0
    fun skipWs() {
        while (pos < data.length && (data[pos] == ' ' || data[pos] == ',' || data[pos] == '\n' || data[pos] == '\t')) {
            pos++
        }
    }
    fun nextCommand(): Char? {
        skipWs()
        if (pos >= data.length) return null
        val c = data[pos]
        pos++
        return c
    }
    fun readNumber(): Float {
        skipWs()
        val start = pos
        if (pos < data.length && (data[pos] == '-' || data[pos] == '+')) pos++
        var dot = false
        while (pos < data.length) {
            val ch = data[pos]
            if (ch.isDigit()) {
                pos++
            } else if (ch == '.' && !dot) {
                dot = true
                pos++
            } else {
                break
            }
        }
        return data.substring(start, pos).toFloatOrNull() ?: 0f
    }
    fun hasNumber(): Boolean {
        skipWs()
        return pos < data.length && (data[pos].isDigit() || data[pos] == '-' || data[pos] == '+' || data[pos] == '.')
    }
}

internal fun refinelLucidePath(data: String): Path {
    val path = Path()
    val cur = RefinelPathCursor(data)
    var cmd = cur.nextCommand()
    while (cmd != null) {
        when (cmd.uppercaseChar()) {
            'M' -> {
                path.moveTo(cur.readNumber(), cur.readNumber())
                while (cur.hasNumber()) path.lineTo(cur.readNumber(), cur.readNumber())
            }
            'L' -> {
                while (cur.hasNumber()) path.lineTo(cur.readNumber(), cur.readNumber())
            }
            'C' -> {
                while (cur.hasNumber()) {
                    val x1 = cur.readNumber()
                    val y1 = cur.readNumber()
                    val x2 = cur.readNumber()
                    val y2 = cur.readNumber()
                    val x = cur.readNumber()
                    val y = cur.readNumber()
                    path.cubicTo(x1, y1, x2, y2, x, y)
                }
            }
            'Z' -> path.close()
            else -> {}
        }
        cmd = cur.nextCommand()
    }
    return path
}

@Composable
fun RefinelVectorIcon(
    shapes: List<ResolvedIconShape>,
    size: Dp,
    color: Color,
    modifier: Modifier = Modifier,
) {
    val parsed = remember(shapes) {
        shapes.map { refinelLucidePath(it.d) to it.filled }
    }
    Canvas(modifier.then(Modifier.size(size))) {
        val factor = this.size.minDimension / 24f
        scale(factor, pivot = Offset.Zero) {
            for ((path, filled) in parsed) {
                if (filled) {
                    drawPath(path, color, style = Fill)
                } else {
                    drawPath(
                        path,
                        color,
                        style = Stroke(width = 2f, cap = StrokeCap.Round, join = StrokeJoin.Round),
                    )
                }
            }
        }
    }
}

@Composable
private fun RefinelResolvedIcon(
    prop: ResolvedPropValue?,
    fallbackName: String,
    size: Dp,
    color: Color,
    modifier: Modifier = Modifier,
) {
    val shapes = (prop as? ResolvedPropValue.Icon)?.shapes.orEmpty()
    if (shapes.isNotEmpty()) {
        RefinelVectorIcon(
            shapes = shapes,
            size = size,
            color = color,
            modifier = modifier,
        )
    } else {
        Icon(
            imageVector = RefinelIcons.vectorFor(fallbackName),
            contentDescription = null,
            tint = color,
            modifier = modifier.size(size),
        )
    }
}

private fun resolvedLineHeightSp(value: ResolvedPropValue?, fontSize: Double): TextUnit = when (value) {
    is ResolvedPropValue.Number -> if (value.value > 0.0) value.value.sp else TextUnit.Unspecified
    is ResolvedPropValue.Percent -> if (value.value > 0.0) (fontSize * value.value / 100.0).sp else TextUnit.Unspecified
    else -> TextUnit.Unspecified
}

private fun resolvedTextDecoration(props: Map<String, ResolvedPropValue>): TextDecoration {
    val ul = (props["underline"] as? ResolvedPropValue.Bool)?.value == true
    val st = (props["strikethrough"] as? ResolvedPropValue.Bool)?.value == true
    return when {
        ul && st -> TextDecoration.combine(listOf(TextDecoration.Underline, TextDecoration.LineThrough))
        ul -> TextDecoration.Underline
        st -> TextDecoration.LineThrough
        else -> TextDecoration.None
    }
}

private fun buildRichAnnotatedString(
    children: List<RenderNode>,
    uiState: RefinelUiState,
    isDark: Boolean,
    baseText: String,
    parentFg: Color,
    parentProps: Map<String, ResolvedPropValue> = emptyMap(),
) = buildAnnotatedString {
    if (baseText.isNotEmpty()) append(baseText)
    fun visit(nodes: List<RenderNode>) {
        for (child in nodes) {
            if (child.kind == "if" || child.kind == "for") {
                visit(child.children)
                continue
            }
            if (child.kind != "span") continue
            val sp = uiState.effectiveProps(child)
            val txt = applyTextTransform(stringValue(sp["value"]) ?: "", sp, parentProps)
            var col = colorValue(sp["color"], isDark) ?: parentFg
            val op = when (val v = sp["opacity"]) {
                is ResolvedPropValue.Number -> v.value.coerceIn(0.0, 1.0).toFloat()
                is ResolvedPropValue.Percent -> (v.value / 100.0).coerceIn(0.0, 1.0).toFloat()
                else -> 1f
            }
            if (op < 1f) col = col.copy(alpha = col.alpha * op)
            val bg = colorValue(sp["bg"], isDark) ?: Color.Unspecified
            val fontSize = numberValue(sp["size"])?.sp ?: TextUnit.Unspecified
            val fontWeight = keywordValue(sp["weight"])?.let { RefinelTypography.fontWeight(it) }
            val fontFamily = sp["font"]?.let { RefinelTypography.fontFamily(it) }
            val letterSpacing = numberValue(sp["letter-spacing"])?.sp ?: TextUnit.Unspecified
            val decoration = resolvedTextDecoration(sp)
            val fontStyle = if (boolValue(sp["italic"]) == true) FontStyle.Italic else null
            val fontFeatureSettings = if (boolValue(sp["tabular-nums"]) == true) "tnum" else null
            withStyle(
                SpanStyle(
                    color = col,
                    background = bg,
                    fontSize = fontSize,
                    fontWeight = fontWeight,
                    fontStyle = fontStyle,
                    fontFamily = fontFamily,
                    fontFeatureSettings = fontFeatureSettings,
                    letterSpacing = letterSpacing,
                    textDecoration = decoration,
                ),
            ) {
                append(txt)
            }
        }
    }
    visit(children)
}

private fun actionValue(value: ResolvedPropValue?): ResolvedPropValue.Action? =
    value as? ResolvedPropValue.Action

private fun iconValue(value: ResolvedPropValue?): String? = when (value) {
    is ResolvedPropValue.Icon -> RefinelIcons.normalize(value.name)
    is ResolvedPropValue.Keyword -> {
        val raw = value.value.trim()
        if (raw.startsWith(":icon/") || raw.startsWith("icon/")) RefinelIcons.normalize(raw) else null
    }
    else -> null
}
