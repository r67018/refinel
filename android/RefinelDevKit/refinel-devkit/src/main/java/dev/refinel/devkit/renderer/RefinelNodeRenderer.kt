package dev.refinel.devkit.renderer

import android.graphics.Typeface
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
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
import androidx.compose.material3.Icon
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.blur
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.PI
import kotlin.math.cos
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
            val modifier = buildContainerModifier(
                props = props,
                isRoot = isRoot,
                isDark = isDark,
                nodeId = node.id,
                replayKey = uiState.animationReplayToken(node),
                onInvokeAction = onInvokeAction,
            )
            Column(
                modifier = modifier,
                verticalArrangement = verticalArrangement,
                horizontalAlignment = alignment,
            ) {
                node.children.forEach { child ->
                    key(child.id) {
                        RefinelNodeRenderer(
                            node = child,
                            uiState = uiState,
                            isRoot = false,
                            onInvokeAction = onInvokeAction,
                            onInvokeEvent = onInvokeEvent,
                            onSetState = onSetState,
                        )
                    }
                }
            }
        }

        "hstack" -> {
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
            val modifier = buildContainerModifier(
                props = props,
                isRoot = isRoot,
                isDark = isDark,
                nodeId = node.id,
                replayKey = uiState.animationReplayToken(node),
                onInvokeAction = onInvokeAction,
            )
            if (wraps) {
                @OptIn(ExperimentalLayoutApi::class)
                FlowRow(
                    modifier = modifier,
                    horizontalArrangement = horizontalArrangement,
                    verticalArrangement = Arrangement.spacedBy(spacing),
                ) {
                    node.children.forEach { child ->
                        key(child.id) {
                            RefinelNodeRenderer(
                                node = child,
                                uiState = uiState,
                                isRoot = false,
                                onInvokeAction = onInvokeAction,
                                onInvokeEvent = onInvokeEvent,
                                onSetState = onSetState,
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
                    node.children.forEach { child ->
                        key(child.id) {
                            RefinelNodeRenderer(
                                node = child,
                                uiState = uiState,
                                isRoot = false,
                                onInvokeAction = onInvokeAction,
                                onInvokeEvent = onInvokeEvent,
                                onSetState = onSetState,
                            )
                        }
                    }
                }
            }
        }

        "box", "zstack" -> {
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
            val modifier = buildContainerModifier(
                props = props,
                isRoot = isRoot,
                isDark = isDark,
                nodeId = node.id,
                replayKey = uiState.animationReplayToken(node),
                onInvokeAction = onInvokeAction,
            )
            Box(
                modifier = modifier,
                contentAlignment = alignment,
            ) {
                node.children.forEach { child ->
                    key(child.id) {
                        RefinelNodeRenderer(
                            node = child,
                            uiState = uiState,
                            isRoot = false,
                            onInvokeAction = onInvokeAction,
                            onInvokeEvent = onInvokeEvent,
                            onSetState = onSetState,
                        )
                    }
                }
            }
        }

        "spacer" -> {
            Spacer(modifier = Modifier.applySizeModifiers(props, false).testTag(node.id))
        }

        "text" -> {
            val textValue = stringValue(props["value"]) ?: ""
            val iconName = iconValue(props["icon"])
            val sizeNum = numberValue(props["size"]) ?: 16.0
            val fontWeight = RefinelTypography.fontWeight(keywordValue(props["weight"]), FontWeight.Normal)
            val fontFamily = RefinelTypography.fontFamily(props["font"])
            val fg = colorValue(props["color"], isDark) ?: defaultForeground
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
            val style = TextStyle(
                fontSize = sizeNum.sp,
                fontWeight = fontWeight,
                fontFamily = fontFamily,
                color = fg,
                lineHeight = lineHeightSp,
                letterSpacing = letterSpacingSp,
                textDecoration = textDecoration,
                textAlign = if (alignKw != null) RefinelTypography.textAlign(alignKw) else TextAlign.Unspecified,
            )
            val modifier = buildLeafModifier(
                props = props,
                isRoot = isRoot,
                isDark = isDark,
                nodeId = node.id,
                replayKey = uiState.animationReplayToken(node),
                defaultHorizontalPadding = null,
                defaultVerticalPadding = null,
                alwaysClip = false,
            )
            val hasSpans = node.children.isNotEmpty()
            if (hasSpans) {
                val annotated = buildRichAnnotatedString(
                    children = node.children,
                    uiState = uiState,
                    isDark = isDark,
                    baseText = textValue,
                    parentFg = fg,
                )
                if (iconName != null) {
                    Row(
                        modifier = modifier,
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Icon(
                            imageVector = RefinelIcons.vectorFor(iconName),
                            contentDescription = null,
                            tint = fg,
                            modifier = Modifier.size(sizeNum.dp),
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
                        Icon(
                            imageVector = RefinelIcons.vectorFor(iconName),
                            contentDescription = null,
                            tint = fg,
                            modifier = Modifier.size(sizeNum.dp),
                        )
                    }
                } else {
                    Row(
                        modifier = modifier,
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Icon(
                            imageVector = RefinelIcons.vectorFor(iconName),
                            contentDescription = null,
                            tint = fg,
                            modifier = Modifier.size(sizeNum.dp),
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

        "span" -> Unit

        "button" -> {
            val labelText = stringValue(props["label"]) ?: ""
            val iconName = iconValue(props["icon"])
            val sizeNum = numberValue(props["size"]) ?: 16.0
            val fontWeight = RefinelTypography.fontWeight(keywordValue(props["weight"]), FontWeight.Medium)
            val fontFamily = RefinelTypography.fontFamily(props["font"])
            val fg = colorValue(props["color"], isDark) ?: defaultForeground
            val radiusNum = numberValue(props["radius"]) ?: 0.0
            val radius = radiusNum.dp
            val bg = colorValue(props["bg"], isDark)
            val borderWidth = numberValue(props["border"]) ?: 0.0
            val borderColor = colorValue(props["border-color"], isDark) ?: defaultForeground
            val paddingVal = numberValue(props["padding"])
            val marginVal = numberValue(props["margin"]) ?: 0.0
            val action = actionValue(props["on-tap"])
            val sourceId = node.editableNodeId
            val hasTapTrigger = uiState.hasAnimationTrigger("tap", sourceId)

            var modifier = Modifier
                .refinelMotion(props, uiState.animationReplayToken(node))
                .applySizeModifiers(props, isRoot)
                .refinelShadow(props)
                .clip(RoundedCornerShape(radius))
            if (bg != null) {
                modifier = modifier.background(bg)
            }
            if (borderWidth > 0.0) {
                modifier = modifier.border(borderWidth.dp, borderColor, RoundedCornerShape(radius))
            }
            modifier = modifier.clickable {
                if (action != null) {
                    onInvokeAction(action.name, action.args)
                }
                if (hasTapTrigger) {
                    onInvokeEvent("tap", sourceId)
                }
            }
            if (isRoot) {
                modifier = modifier.safeDrawingPadding()
            }
            val isIconOnly = iconName != null && labelText.isEmpty()
            val hasExplicitSize = numberValue(props["width"]) != null || percentValue(props["width"]) != null || numberValue(props["height"]) != null || percentValue(props["height"]) != null
            modifier = if (paddingVal != null) {
                modifier.padding(paddingVal.dp)
            } else if (isIconOnly && hasExplicitSize) {
                modifier
            } else if (isIconOnly) {
                modifier.padding(10.dp)
            } else {
                modifier.padding(horizontal = 16.dp, vertical = 10.dp)
            }
            if (marginVal > 0.0) {
                modifier = modifier.padding(marginVal.dp)
            }
            modifier = modifier.testTag(node.id)

            val textStyle = TextStyle(
                fontSize = sizeNum.sp,
                fontWeight = fontWeight,
                fontFamily = fontFamily,
                color = fg,
            )

            Box(
                modifier = modifier,
                contentAlignment = Alignment.Center,
            ) {
                if (iconName != null) {
                    if (labelText.isEmpty()) {
                        Icon(
                            imageVector = RefinelIcons.vectorFor(iconName),
                            contentDescription = null,
                            tint = fg,
                            modifier = Modifier.size(sizeNum.dp),
                        )
                    } else {
                        Row(
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Icon(
                                imageVector = RefinelIcons.vectorFor(iconName),
                                contentDescription = null,
                                tint = fg,
                                modifier = Modifier.size(sizeNum.dp),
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
            val sizeNum = numberValue(props["size"]) ?: 16.0
            val fontWeight = RefinelTypography.fontWeight(keywordValue(props["weight"]), FontWeight.Normal)
            val fontFamily = RefinelTypography.fontFamily(props["font"])
            val fg = colorValue(props["color"], isDark) ?: defaultForeground
            val alignKw = keywordValue(props["align"])
            val submitAction = actionValue(props["on-submit"])
            val changeAction = actionValue(props["on-change"])
            val sourceId = node.editableNodeId
            val hasSubmitTrigger = uiState.hasAnimationTrigger("submit", sourceId)

            RefinelTextFieldNode(
                nodeId = node.id,
                placeholder = placeholder,
                stateName = bound?.stateName,
                externalValue = bound?.value ?: "",
                props = props,
                isRoot = isRoot,
                isDark = isDark,
                replayKey = uiState.animationReplayToken(node),
                textStyle = TextStyle(
                    fontSize = sizeNum.sp,
                    fontWeight = fontWeight,
                    fontFamily = fontFamily,
                    color = fg,
                    textAlign = if (alignKw != null) RefinelTypography.textAlign(alignKw) else TextAlign.Unspecified,
                ),
                placeholderStyle = TextStyle(
                    fontSize = sizeNum.sp,
                    fontWeight = fontWeight,
                    fontFamily = fontFamily,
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
            val alt = stringValue(props["alt"]) ?: stringValue(props["src"]) ?: "Image"
            val widthVal = numberValue(props["width"]) ?: 200.0
            val heightVal = numberValue(props["height"]) ?: 140.0
            Box(
                modifier = Modifier
                    .width(widthVal.dp)
                    .height(heightVal.dp)
                    .background(defaultForeground.copy(alpha = 0.08f))
                    .testTag(node.id),
                contentAlignment = Alignment.Center,
            ) {
                BasicText(text = alt, style = TextStyle(color = defaultForeground.copy(alpha = 0.6f)))
            }
        }

        "toggle" -> {
            val label = stringValue(props["label"]) ?: ""
            val bound = props["bind"] as? ResolvedPropValue.StateBind
            val checked = bound?.value == "true"
            val accent = colorValue(props["accent"], isDark) ?: Color(0xFF2563EB)
            val changeAction = actionValue(props["on-change"])
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(10.dp),
                modifier = Modifier
                    .clickable {
                        if (bound != null) {
                            onSetState(bound.stateName, RuntimeValue.Bool(!checked))
                        }
                        if (changeAction != null) {
                            onInvokeAction(changeAction.name, changeAction.args)
                        }
                    }
                    .testTag(node.id),
            ) {
                if (label.isNotEmpty()) {
                    BasicText(text = label, style = TextStyle(color = defaultForeground))
                }
                Box(
                    modifier = Modifier
                        .width(44.dp)
                        .height(24.dp)
                        .clip(RoundedCornerShape(12.dp))
                        .background(if (checked) accent else defaultForeground.copy(alpha = 0.2f))
                        .padding(2.dp),
                    contentAlignment = if (checked) Alignment.CenterEnd else Alignment.CenterStart,
                ) {
                    Box(
                        modifier = Modifier
                            .width(20.dp)
                            .height(20.dp)
                            .clip(RoundedCornerShape(10.dp))
                            .background(Color.White),
                    )
                }
            }
        }

        "checkbox" -> {
            val label = stringValue(props["label"]) ?: ""
            val bound = props["bind"] as? ResolvedPropValue.StateBind
            val checked = bound?.value == "true"
            val accent = colorValue(props["accent"], isDark) ?: Color(0xFF2563EB)
            val changeAction = actionValue(props["on-change"])
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                modifier = Modifier
                    .clickable {
                        if (bound != null) {
                            onSetState(bound.stateName, RuntimeValue.Bool(!checked))
                        }
                        if (changeAction != null) {
                            onInvokeAction(changeAction.name, changeAction.args)
                        }
                    }
                    .testTag(node.id),
            ) {
                Box(
                    modifier = Modifier
                        .width(20.dp)
                        .height(20.dp)
                        .clip(RoundedCornerShape(5.dp))
                        .background(if (checked) accent else defaultForeground.copy(alpha = 0.14f)),
                    contentAlignment = Alignment.Center,
                ) {
                    if (checked) {
                        BasicText(text = "✓", style = TextStyle(color = Color.White, fontSize = 13.sp))
                    }
                }
                if (label.isNotEmpty()) {
                    BasicText(text = label, style = TextStyle(color = defaultForeground))
                }
            }
        }

        "slider", "select", "date-picker", "text-area", "password-field", "spinner" -> {
            val bound = props["bind"] as? ResolvedPropValue.StateBind
            val placeholder = stringValue(props["placeholder"]) ?: node.kind
            val display = bound?.value?.ifEmpty { placeholder } ?: placeholder
            Box(
                modifier = Modifier
                    .background(defaultForeground.copy(alpha = 0.08f))
                    .padding(horizontal = 12.dp, vertical = 10.dp)
                    .testTag(node.id),
            ) {
                BasicText(text = display, style = TextStyle(color = defaultForeground))
            }
        }

        "grid" -> {
            val anchor = alignAnchor(keywordValue(props["align"]))
            val baseGap = numberValue(props["gap"]) ?: 0.0
            val colGap = (numberValue(props["column-gap"]) ?: baseGap).dp
            val rowGap = (numberValue(props["row-gap"]) ?: baseGap).dp
            val cols = (numberValue(props["columns"])?.let { kotlin.math.round(it).toInt() } ?: 2).coerceAtLeast(1)
            val modifier = buildContainerModifier(
                props = props,
                isRoot = isRoot,
                isDark = isDark,
                nodeId = node.id,
                replayKey = uiState.animationReplayToken(node),
                onInvokeAction = onInvokeAction,
                defaultFillWidth = true,
            )
            val flatChildren = flattenGridChildren(node.children)
            RefinelDevGrid(
                columns = cols,
                columnGap = colGap,
                rowGap = rowGap,
                horizontalAlignment = anchor.horizontal,
                verticalAlignment = anchor.vertical,
                modifier = modifier,
            ) {
                flatChildren.forEach { child ->
                    key(child.id) {
                        RefinelNodeRenderer(
                            node = child,
                            uiState = uiState,
                            isRoot = false,
                            onInvokeAction = onInvokeAction,
                            onInvokeEvent = onInvokeEvent,
                            onSetState = onSetState,
                        )
                    }
                }
            }
        }

        "divider" -> {
            val vertical = keywordValue(props["orientation"]) == "vertical"
            val thickness = numberValue(props["thickness"]) ?: 1.0
            val color = colorValue(props["color"], isDark) ?: defaultForeground.copy(alpha = 0.2f)
            Box(
                modifier = (if (vertical) {
                    Modifier.fillMaxHeight().width(thickness.dp)
                } else {
                    Modifier.fillMaxWidth().height(thickness.dp)
                })
                    .background(color)
                    .testTag(node.id),
            )
        }

        "if" -> {
            val activeChild = node.children.firstOrNull()
            if (activeChild != null) {
                key(node.id) {
                    RefinelNodeRenderer(
                        node = activeChild,
                        uiState = uiState,
                        isRoot = isRoot,
                        onInvokeAction = onInvokeAction,
                        onInvokeEvent = onInvokeEvent,
                        onSetState = onSetState,
                    )
                }
            }
        }

        "for" -> {
            node.children.forEach { child ->
                key(child.id) {
                    RefinelNodeRenderer(
                        node = child,
                        uiState = uiState,
                        isRoot = false,
                        onInvokeAction = onInvokeAction,
                        onInvokeEvent = onInvokeEvent,
                        onSetState = onSetState,
                    )
                }
            }
        }

        else -> {
            val modifier = (if (isRoot) Modifier.fillMaxSize().safeDrawingPadding() else Modifier)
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

    val fieldModifier = buildLeafModifier(
        props = props,
        isRoot = isRoot,
        isDark = isDark,
        nodeId = nodeId,
        replayKey = replayKey,
        defaultHorizontalPadding = 12.dp,
        defaultVerticalPadding = 10.dp,
        alwaysClip = true,
    )

    BasicTextField(
        value = localText,
        onValueChange = { nextValue ->
            if (nextValue == localText) return@BasicTextField
            localText = nextValue
            if (stateName != null) {
                pendingEchoes.add(nextValue)
                if (pendingEchoes.size > 32) {
                    pendingEchoes.removeAt(0)
                }
                onSetState(stateName, RuntimeValue.StringVal(nextValue))
            }
        },
        singleLine = true,
        keyboardOptions = if (onSubmit != null) KeyboardOptions(imeAction = ImeAction.Done) else KeyboardOptions.Default,
        keyboardActions = if (onSubmit != null) KeyboardActions(onDone = { onSubmit() }) else KeyboardActions.Default,
        textStyle = textStyle,
        cursorBrush = SolidColor(textStyle.color),
        modifier = fieldModifier,
        decorationBox = { innerTextField ->
            Box(contentAlignment = Alignment.CenterStart) {
                if (localText.isEmpty()) {
                    BasicText(text = placeholder, style = placeholderStyle)
                }
                innerTextField()
            }
        },
    )
}

private fun Modifier.refinelShadow(props: Map<String, ResolvedPropValue>): Modifier {
    val strength = numberValue(props["shadow"]) ?: return this
    val alpha = (strength / 100.0).coerceIn(0.0, 1.0)
    if (alpha <= 0.0) return this
    val radius = numberValue(props["radius"]) ?: 0.0
    val elevation = (4.0 + alpha * 12.0).dp
    return this.shadow(
        elevation = elevation,
        shape = RoundedCornerShape(radius.dp),
        clip = false,
        ambientColor = Color.Black.copy(alpha = alpha.toFloat()),
        spotColor = Color.Black.copy(alpha = alpha.toFloat()),
    )
}

private fun flattenGridChildren(children: List<RenderNode>): List<RenderNode> {
    val result = mutableListOf<RenderNode>()
    for (child in children) {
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
        modifier = modifier.fillMaxWidth()
    } else if (widthPercent != null) {
        modifier = modifier.fillMaxWidth((widthPercent / 100.0).coerceIn(0.0, 1.0).toFloat())
    } else if (width != null) {
        modifier = modifier.width(width.dp)
    }
    if (heightFill) {
        modifier = modifier.fillMaxHeight()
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
private fun buildContainerModifier(
    props: Map<String, ResolvedPropValue>,
    isRoot: Boolean,
    isDark: Boolean,
    nodeId: String,
    replayKey: Int,
    onInvokeAction: (String, List<RuntimeValue>) -> Unit = { _, _ -> },
    defaultFillWidth: Boolean = false,
): Modifier {
    val shape = resolvedCornerShape(props)
    val hasCorners = hasAnyCornerRadius(props)
    var modifier = Modifier
        .refinelMotion(props, replayKey)
        .applySizeModifiers(props, isRoot, defaultFillWidth)
        .refinelShadow(props)
    if (hasCorners) {
        modifier = modifier.clip(shape)
    }
    modifier = modifier.refinelBackground(props, isDark)
    modifier = modifier.refinelBorder(props, isDark, shape)
    val tapAction = actionValue(props["on-tap"])
    if (tapAction != null) {
        modifier = modifier.clickable { onInvokeAction(tapAction.first, tapAction.second) }
    }
    val scrollAxis = when (val s = props["scroll"]) {
        is ResolvedPropValue.Bool -> if (s.value) "vertical" else "none"
        is ResolvedPropValue.Keyword -> s.value.trimStart(':').lowercase()
        else -> "none"
    }
    when (scrollAxis) {
        "vertical", "y" -> modifier = modifier.verticalScroll(rememberScrollState())
        "horizontal", "x" -> modifier = modifier.horizontalScroll(rememberScrollState())
        "both", "xy" -> modifier = modifier.verticalScroll(rememberScrollState()).horizontalScroll(rememberScrollState())
    }
    if (isRoot) {
        modifier = modifier.safeDrawingPadding()
    }
    val basePad = numberValue(props["padding"]) ?: 0.0
    val padX = (numberValue(props["padding-x"]) ?: basePad).dp
    val padY = (numberValue(props["padding-y"]) ?: basePad).dp
    modifier = modifier.padding(horizontal = padX, vertical = padY)
    val baseMargin = numberValue(props["margin"]) ?: 0.0
    val marginX = numberValue(props["margin-x"]) ?: baseMargin
    val marginY = numberValue(props["margin-y"]) ?: baseMargin
    if (marginX > 0.0 || marginY > 0.0) {
        modifier = modifier.padding(horizontal = marginX.dp, vertical = marginY.dp)
    }
    return modifier.refinelVisualEffects(props).testTag(nodeId)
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
): Modifier {
    val shape = resolvedCornerShape(props)
    val hasCorners = hasAnyCornerRadius(props)
    var modifier = Modifier
        .refinelMotion(props, replayKey)
        .applySizeModifiers(props, isRoot)
        .refinelShadow(props)
    when {
        hasCorners -> modifier = modifier.clip(shape)
        alwaysClip -> modifier = modifier.clip(RoundedCornerShape(0.dp))
    }
    modifier = modifier.refinelBackground(props, isDark)
    modifier = modifier.refinelBorder(props, isDark, shape)
    if (isRoot) {
        modifier = modifier.safeDrawingPadding()
    }
    val paddingVal = numberValue(props["padding"])
    modifier = when {
        paddingVal != null -> modifier.padding(paddingVal.dp)
        defaultHorizontalPadding != null && defaultVerticalPadding != null ->
            modifier.padding(horizontal = defaultHorizontalPadding, vertical = defaultVerticalPadding)
        else -> modifier
    }
    val marginVal = numberValue(props["margin"])
    if (marginVal != null && marginVal > 0.0) {
        modifier = modifier.padding(marginVal.dp)
    }
    return modifier.refinelVisualEffects(props).testTag(nodeId)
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
    is ResolvedPropValue.Color, is ResolvedPropValue.LinearGradient, is ResolvedPropValue.Action, null -> null
}

private fun numberValue(value: ResolvedPropValue?): Double? =
    (value as? ResolvedPropValue.Number)?.value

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

private fun resolvedCornerShape(props: Map<String, ResolvedPropValue>): RoundedCornerShape {
    val base = numberValue(props["radius"]) ?: 0.0
    val top = numberValue(props["radius-top"]) ?: base
    val bottom = numberValue(props["radius-bottom"]) ?: base
    val tl = (numberValue(props["radius-top-left"]) ?: top).dp
    val tr = (numberValue(props["radius-top-right"]) ?: top).dp
    val br = (numberValue(props["radius-bottom-right"]) ?: bottom).dp
    val bl = (numberValue(props["radius-bottom-left"]) ?: bottom).dp
    return RoundedCornerShape(topStart = tl, topEnd = tr, bottomEnd = br, bottomStart = bl)
}

private fun Modifier.refinelBackground(
    props: Map<String, ResolvedPropValue>,
    isDark: Boolean,
): Modifier {
    var out = this
    val backdropBlur = numberValue(props["backdrop-blur"]) ?: 0.0
    if (backdropBlur > 0.0) {
        out = out.background(if (isDark) Color.White.copy(alpha = 0.14f) else Color.White.copy(alpha = 0.45f))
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
                drawRect(
                    brush = Brush.linearGradient(
                        colorStops = stops,
                        start = Offset(size.width * sx, size.height * sy),
                        end = Offset(size.width * ex, size.height * ey),
                    ),
                )
            }
        }
        else -> {
            val c = colorValue(bg, isDark)
            if (c != null) out.background(c) else out
        }
    }
}

private fun Modifier.refinelBorder(
    props: Map<String, ResolvedPropValue>,
    isDark: Boolean,
    shape: RoundedCornerShape,
): Modifier {
    val base = numberValue(props["border"]) ?: 0.0
    val top = numberValue(props["border-top"]) ?: base
    val right = numberValue(props["border-right"]) ?: base
    val bottom = numberValue(props["border-bottom"]) ?: base
    val left = numberValue(props["border-left"]) ?: base
    if (top <= 0.0 && right <= 0.0 && bottom <= 0.0 && left <= 0.0) return this
    val defaultColor = if (isDark) Color(0xFFF8FAFC) else Color(0xFF0F172A)
    val color = colorValue(props["border-color"], isDark) ?: defaultColor
    if (top == right && top == bottom && top == left) {
        return this.border(top.dp, color, shape)
    }
    return this.drawWithContent {
        drawContent()
        val t = top.dp.toPx()
        val r = right.dp.toPx()
        val b = bottom.dp.toPx()
        val l = left.dp.toPx()
        if (t > 0f) drawLine(color, Offset(0f, t / 2f), Offset(size.width, t / 2f), strokeWidth = t)
        if (b > 0f) drawLine(color, Offset(0f, size.height - b / 2f), Offset(size.width, size.height - b / 2f), strokeWidth = b)
        if (l > 0f) drawLine(color, Offset(l / 2f, 0f), Offset(l / 2f, size.height), strokeWidth = l)
        if (r > 0f) drawLine(color, Offset(size.width - r / 2f, 0f), Offset(size.width - r / 2f, size.height), strokeWidth = r)
    }
}

private fun Modifier.refinelVisualEffects(props: Map<String, ResolvedPropValue>): Modifier {
    var out = this
    val blurVal = numberValue(props["blur"]) ?: 0.0
    if (blurVal > 0.0) {
        out = out.blur(blurVal.dp)
    }
    val opacityVal = when (val v = props["opacity"]) {
        is ResolvedPropValue.Number -> v.value.coerceIn(0.0, 1.0).toFloat()
        is ResolvedPropValue.Percent -> (v.value / 100.0).coerceIn(0.0, 1.0).toFloat()
        else -> 1f
    }
    val scaleVal = when (val v = props["scale"]) {
        is ResolvedPropValue.Number -> v.value.coerceAtLeast(0.0).toFloat()
        is ResolvedPropValue.Percent -> (v.value / 100.0).coerceAtLeast(0.0).toFloat()
        else -> 1f
    }
    val rotateVal = numberValue(props["rotate"])?.toFloat() ?: 0f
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
            val txt = stringValue(sp["value"]) ?: ""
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
            withStyle(
                SpanStyle(
                    color = col,
                    background = bg,
                    fontSize = fontSize,
                    fontWeight = fontWeight,
                    fontFamily = fontFamily,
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
