package dev.refinel.devkit.renderer

import android.graphics.Typeface
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.material.icons.Icons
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
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.refinel.devkit.protocol.RefinelRgba
import dev.refinel.devkit.protocol.RenderNode
import dev.refinel.devkit.protocol.ResolvedPropValue
import dev.refinel.devkit.protocol.RuntimeValue
import dev.refinel.devkit.transport.RefinelColorSchemePreference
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
        else -> TextAlign.Center
    }
}

fun RefinelRgba.toComposeColor(): Color = Color(red = red, green = green, blue = blue, alpha = alpha)

fun parseRefinelHexColor(hex: String): Color? = RefinelRgba.parseHex(hex)?.toComposeColor()

@Composable
fun resolveActiveDarkTheme(preference: RefinelColorSchemePreference): Boolean = when (preference) {
    RefinelColorSchemePreference.System -> isSystemInDarkTheme()
    RefinelColorSchemePreference.Light -> false
    RefinelColorSchemePreference.Dark -> true
}

/**
 * Recursively renders a Refinel [RenderNode] tree with visual parity to `refinel-target-compose`.
 * Merges 60fps local and remote `PreviewPatch` overlays without disturbing live runtime state.
 */
@Composable
fun RefinelNodeRenderer(
    node: RenderNode,
    uiState: RefinelUiState,
    isRoot: Boolean = false,
    allowEditing: Boolean = true,
    onSelectNode: (String) -> Unit = {},
    onInvokeAction: (String, List<RuntimeValue>) -> Unit = { _, _ -> },
    onSetState: (String, RuntimeValue) -> Unit = { _, _ -> },
) {
    val isDark = resolveActiveDarkTheme(uiState.colorSchemeOverride)
    val defaultForeground = if (isDark) Color(0xFFF8FAFC) else Color(0xFF0F172A)
    val editModeActive = allowEditing && uiState.isEditMode
    val isSelected = editModeActive && uiState.selectedNodeId == node.id

    val props: Map<String, ResolvedPropValue> = remember(
        node,
        allowEditing,
        uiState.liveNodeOverrides,
        uiState.liveColorTokenOverrides,
        uiState.liveNumberTokenOverrides,
        uiState.remotePreviewOverrides,
    ) {
        if (allowEditing) {
            uiState.effectiveProps(node)
        } else {
            node.props.associate { it.name to it.value }
        }
    }

    val renderInner: @Composable () -> Unit = {
        when (node.kind) {
            "vstack" -> {
                val alignment = when (keywordValue(props["align"])?.lowercase()) {
                    "leading", "left" -> Alignment.Start
                    "trailing", "right" -> Alignment.End
                    else -> Alignment.CenterHorizontally
                }
                val spacing = (numberValue(props["gap"]) ?: 0.0).dp
                val modifier = buildContainerModifier(
                    props = props,
                    isRoot = isRoot,
                    isDark = isDark,
                    nodeId = node.id,
                    editModeActive = editModeActive,
                    isSelected = isSelected,
                    onSelectNode = { onSelectNode(node.id) },
                )
                Column(
                    modifier = modifier,
                    verticalArrangement = Arrangement.spacedBy(spacing),
                    horizontalAlignment = alignment,
                ) {
                    node.children.forEach { child ->
                        key(child.id) {
                            RefinelNodeRenderer(
                                node = child,
                                uiState = uiState,
                                isRoot = false,
                                allowEditing = allowEditing,
                                onSelectNode = onSelectNode,
                                onInvokeAction = onInvokeAction,
                                onSetState = onSetState,
                            )
                        }
                    }
                }
            }

            "hstack" -> {
                val alignment = when (keywordValue(props["align"])?.lowercase()) {
                    "top" -> Alignment.Top
                    "bottom" -> Alignment.Bottom
                    else -> Alignment.CenterVertically
                }
                val spacing = (numberValue(props["gap"]) ?: 0.0).dp
                val modifier = buildContainerModifier(
                    props = props,
                    isRoot = isRoot,
                    isDark = isDark,
                    nodeId = node.id,
                    editModeActive = editModeActive,
                    isSelected = isSelected,
                    onSelectNode = { onSelectNode(node.id) },
                )
                Row(
                    modifier = modifier,
                    horizontalArrangement = Arrangement.spacedBy(spacing),
                    verticalAlignment = alignment,
                ) {
                    node.children.forEach { child ->
                        key(child.id) {
                            RefinelNodeRenderer(
                                node = child,
                                uiState = uiState,
                                isRoot = false,
                                allowEditing = allowEditing,
                                onSelectNode = onSelectNode,
                                onInvokeAction = onInvokeAction,
                                onSetState = onSetState,
                            )
                        }
                    }
                }
            }

            "box" -> {
                val alignment = when (keywordValue(props["align"])?.lowercase()) {
                    "leading", "left" -> Alignment.CenterStart
                    "trailing", "right" -> Alignment.CenterEnd
                    "top" -> Alignment.TopCenter
                    "bottom" -> Alignment.BottomCenter
                    "top-leading" -> Alignment.TopStart
                    "top-trailing" -> Alignment.TopEnd
                    "bottom-leading" -> Alignment.BottomStart
                    "bottom-trailing" -> Alignment.BottomEnd
                    else -> Alignment.Center
                }
                val modifier = buildContainerModifier(
                    props = props,
                    isRoot = isRoot,
                    isDark = isDark,
                    nodeId = node.id,
                    editModeActive = editModeActive,
                    isSelected = isSelected,
                    onSelectNode = { onSelectNode(node.id) },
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
                                allowEditing = allowEditing,
                                onSelectNode = onSelectNode,
                                onInvokeAction = onInvokeAction,
                                onSetState = onSetState,
                            )
                        }
                    }
                }
            }

            "text" -> {
                val textValue = stringValue(props["value"]) ?: ""
                val iconName = iconValue(props["icon"])
                val sizeNum = numberValue(props["size"]) ?: 16.0
                val fontWeight = RefinelTypography.fontWeight(keywordValue(props["weight"]), FontWeight.Normal)
                val fontFamily = RefinelTypography.fontFamily(props["font"])
                val fg = colorValue(props["color"], isDark) ?: defaultForeground
                val alignKw = keywordValue(props["align"])
                val style = TextStyle(
                    fontSize = sizeNum.sp,
                    fontWeight = fontWeight,
                    fontFamily = fontFamily,
                    color = fg,
                    textAlign = if (alignKw != null) RefinelTypography.textAlign(alignKw) else TextAlign.Unspecified,
                )
                val modifier = buildLeafModifier(
                    props = props,
                    isRoot = isRoot,
                    isDark = isDark,
                    nodeId = node.id,
                    defaultHorizontalPadding = null,
                    defaultVerticalPadding = null,
                    alwaysClip = false,
                    editModeActive = editModeActive,
                    isSelected = isSelected,
                    onSelectNode = { onSelectNode(node.id) },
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
                        BasicText(text = textValue, style = style)
                    }
                } else {
                    BasicText(
                        text = textValue,
                        style = style,
                        modifier = modifier,
                    )
                }
            }

            "button" -> {
                val labelText = stringValue(props["label"]) ?: ""
                val iconName = iconValue(props["icon"])
                val sizeNum = numberValue(props["size"]) ?: 16.0
                val fontWeight = RefinelTypography.fontWeight(keywordValue(props["weight"]), FontWeight.Medium)
                val fontFamily = RefinelTypography.fontFamily(props["font"])
                val fg = colorValue(props["color"], isDark) ?: defaultForeground
                val radius = (numberValue(props["radius"]) ?: 0.0).dp
                val bg = colorValue(props["bg"], isDark)
                val paddingVal = numberValue(props["padding"])
                val actionName = actionValue(props["on-tap"])

                var modifier = Modifier.applySizeModifiers(props, isRoot)
                modifier = modifier.clip(RoundedCornerShape(radius))
                if (bg != null) {
                    modifier = modifier.background(bg)
                }
                if (isSelected) {
                    modifier = modifier.background(
                        (if (isDark) Color.White else Color.Black).copy(alpha = 0.065f)
                    )
                }
                modifier = modifier.clickable {
                    if (editModeActive) {
                        onSelectNode(node.id)
                    } else if (actionName != null) {
                        onInvokeAction(actionName, emptyList())
                    }
                }
                modifier = if (paddingVal != null) {
                    modifier.padding(paddingVal.dp)
                } else {
                    modifier.padding(horizontal = 16.dp, vertical = 10.dp)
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

                RefinelTextFieldNode(
                    nodeId = node.id,
                    placeholder = placeholder,
                    stateName = bound?.stateName,
                    externalValue = bound?.value ?: "",
                    props = props,
                    isRoot = isRoot,
                    isDark = isDark,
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
                    editModeActive = editModeActive,
                    isSelected = isSelected,
                    onSelectNode = { onSelectNode(node.id) },
                    onSetState = onSetState,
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
                            allowEditing = allowEditing,
                            onSelectNode = onSelectNode,
                            onInvokeAction = onInvokeAction,
                            onSetState = onSetState,
                        )
                    }
                }
            }

            else -> {
                BasicText(
                    text = node.kind,
                    style = TextStyle(
                        fontSize = 12.sp,
                        fontFamily = FontFamily.Monospace,
                        color = defaultForeground.copy(alpha = 0.6f),
                    ),
                    modifier = Modifier.testTag(node.id),
                )
            }
        }
    }

    if (isSelected) {
        Box {
            renderInner()
            Box(
                modifier = Modifier
                    .align(Alignment.TopStart)
                    .padding(if (isRoot) 10.dp else 2.dp)
                    .shadow(elevation = 4.dp, shape = CircleShape)
                    .clip(CircleShape)
                    .background(if (isDark) Color(0xFF0A84FF) else Color(0xFF007AFF))
                    .padding(horizontal = 8.dp, vertical = 3.dp),
            ) {
                BasicText(
                    text = node.id,
                    style = TextStyle(
                        fontSize = 10.sp,
                        fontWeight = FontWeight.SemiBold,
                        fontFamily = FontFamily.Monospace,
                        color = Color.White,
                    ),
                )
            }
        }
    } else {
        renderInner()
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
    textStyle: TextStyle,
    placeholderStyle: TextStyle,
    editModeActive: Boolean,
    isSelected: Boolean,
    onSelectNode: () -> Unit,
    onSetState: (String, RuntimeValue) -> Unit,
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
        defaultHorizontalPadding = 12.dp,
        defaultVerticalPadding = 10.dp,
        alwaysClip = true,
        editModeActive = false,
        isSelected = isSelected,
        onSelectNode = {},
    )

    Box {
        BasicTextField(
            value = localText,
            onValueChange = { nextValue ->
                if (editModeActive || nextValue == localText) return@BasicTextField
                localText = nextValue
                if (stateName != null) {
                    pendingEchoes.add(nextValue)
                    if (pendingEchoes.size > 32) {
                        pendingEchoes.removeAt(0)
                    }
                    onSetState(stateName, RuntimeValue.StringVal(nextValue))
                }
            },
            enabled = !editModeActive,
            singleLine = true,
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
        if (editModeActive) {
            Box(
                modifier = Modifier
                    .matchParentSize()
                    .clickable(
                        interactionSource = remember { MutableInteractionSource() },
                        indication = null,
                        onClick = onSelectNode,
                    ),
            )
        }
    }
}

private fun Modifier.applySizeModifiers(
    props: Map<String, ResolvedPropValue>,
    isRoot: Boolean,
): Modifier {
    val width = numberValue(props["width"])
    val height = numberValue(props["height"])
    return when {
        width != null && height != null -> this.width(width.dp).height(height.dp)
        width != null && isRoot -> this.width(width.dp).fillMaxHeight()
        width != null -> this.width(width.dp)
        height != null && isRoot -> this.fillMaxWidth().height(height.dp)
        height != null -> this.height(height.dp)
        isRoot -> this.fillMaxSize()
        else -> this
    }
}

private fun buildContainerModifier(
    props: Map<String, ResolvedPropValue>,
    isRoot: Boolean,
    isDark: Boolean,
    nodeId: String,
    editModeActive: Boolean,
    isSelected: Boolean,
    onSelectNode: () -> Unit,
): Modifier {
    var modifier = Modifier.applySizeModifiers(props, isRoot)
    val radius = numberValue(props["radius"])
    if (radius != null) {
        modifier = modifier.clip(RoundedCornerShape(radius.dp))
    }
    val bg = colorValue(props["bg"], isDark)
    if (bg != null) {
        modifier = modifier.background(bg)
    }
    if (isSelected) {
        modifier = modifier.background((if (isDark) Color.White else Color.Black).copy(alpha = 0.065f))
    }
    if (editModeActive) {
        modifier = modifier.clickable(onClick = onSelectNode)
    }
    val padding = (numberValue(props["padding"]) ?: 0.0).dp
    modifier = modifier.padding(padding)
    return modifier.testTag(nodeId)
}

private fun buildLeafModifier(
    props: Map<String, ResolvedPropValue>,
    isRoot: Boolean,
    isDark: Boolean,
    nodeId: String,
    defaultHorizontalPadding: Dp?,
    defaultVerticalPadding: Dp?,
    alwaysClip: Boolean,
    editModeActive: Boolean,
    isSelected: Boolean,
    onSelectNode: () -> Unit,
): Modifier {
    var modifier = Modifier.applySizeModifiers(props, isRoot)
    val radius = numberValue(props["radius"])
    when {
        radius != null -> modifier = modifier.clip(RoundedCornerShape(radius.dp))
        alwaysClip -> modifier = modifier.clip(RoundedCornerShape(0.dp))
    }
    val bg = colorValue(props["bg"], isDark)
    if (bg != null) {
        modifier = modifier.background(bg)
    }
    if (isSelected) {
        modifier = modifier.background((if (isDark) Color.White else Color.Black).copy(alpha = 0.065f))
    }
    if (editModeActive) {
        modifier = modifier.clickable(onClick = onSelectNode)
    }
    val paddingVal = numberValue(props["padding"])
    modifier = when {
        paddingVal != null -> modifier.padding(paddingVal.dp)
        defaultHorizontalPadding != null && defaultVerticalPadding != null ->
            modifier.padding(horizontal = defaultHorizontalPadding, vertical = defaultVerticalPadding)
        else -> modifier
    }
    return modifier.testTag(nodeId)
}

private fun stringValue(value: ResolvedPropValue?): String? = when (value) {
    is ResolvedPropValue.Str -> value.value
    is ResolvedPropValue.Number -> value.value.toString()
    is ResolvedPropValue.Bool -> value.value.toString()
    is ResolvedPropValue.Keyword -> value.value
    is ResolvedPropValue.StateBind -> value.value
    is ResolvedPropValue.Icon -> value.name
    is ResolvedPropValue.Color, is ResolvedPropValue.Action, null -> null
}

private fun numberValue(value: ResolvedPropValue?): Double? =
    (value as? ResolvedPropValue.Number)?.value

private fun keywordValue(value: ResolvedPropValue?): String? = when (value) {
    is ResolvedPropValue.Keyword -> RefinelTypography.normalizeKeyword(value.value)
    is ResolvedPropValue.Str -> RefinelTypography.normalizeKeyword(value.value)
    else -> null
}

private fun colorValue(value: ResolvedPropValue?, isDark: Boolean): Color? = when (value) {
    is ResolvedPropValue.Color -> parseRefinelHexColor(if (isDark) value.dark else value.light)
    is ResolvedPropValue.Str -> parseRefinelHexColor(value.value)
    else -> null
}

private fun actionValue(value: ResolvedPropValue?): String? =
    (value as? ResolvedPropValue.Action)?.name

private fun iconValue(value: ResolvedPropValue?): String? = when (value) {
    is ResolvedPropValue.Icon -> RefinelIcons.normalize(value.name)
    is ResolvedPropValue.Keyword -> {
        val raw = value.value.trim()
        if (raw.startsWith(":icon/") || raw.startsWith("icon/")) RefinelIcons.normalize(raw) else null
    }
    else -> null
}
