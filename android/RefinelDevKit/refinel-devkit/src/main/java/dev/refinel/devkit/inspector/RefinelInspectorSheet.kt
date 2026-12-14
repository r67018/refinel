@file:OptIn(ExperimentalMaterial3Api::class)

package dev.refinel.devkit.inspector

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.AutoAwesome
import androidx.compose.material.icons.rounded.Bolt
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.Delete
import androidx.compose.material.icons.rounded.Lock
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.refinel.devkit.protocol.RefinelColorPair
import dev.refinel.devkit.protocol.RefinelRgba
import dev.refinel.devkit.protocol.LiteralValue
import dev.refinel.devkit.protocol.PropProvenance
import dev.refinel.devkit.protocol.RenderNode
import dev.refinel.devkit.protocol.ResolvedProp
import dev.refinel.devkit.protocol.ResolvedPropValue
import dev.refinel.devkit.protocol.RewriteOp
import dev.refinel.devkit.protocol.TokenCategory
import dev.refinel.devkit.protocol.TokensSnapshot
import dev.refinel.devkit.renderer.RefinelIcons
import dev.refinel.devkit.renderer.RefinelTypography
import dev.refinel.devkit.renderer.parseRefinelHexColor
import dev.refinel.devkit.renderer.resolveActiveDarkTheme
import dev.refinel.devkit.renderer.toComposeColor
import dev.refinel.devkit.transport.RefinelDevClient
import dev.refinel.devkit.transport.RefinelUiState
import kotlin.math.roundToInt

private data class InspectorPalette(
    val sheetBackground: Color,
    val cardBackground: Color,
    val recessedBackground: Color,
    val pillBackground: Color,
    val primaryText: Color,
    val secondaryText: Color,
    val accent: Color,
    val thumbBackground: Color,
)

private fun inspectorPalette(isDark: Boolean): InspectorPalette = if (isDark) {
    InspectorPalette(
        sheetBackground = Color(0xFF1C1E24),
        cardBackground = Color(0xFF252830),
        recessedBackground = Color(0xFF1A1C22),
        pillBackground = Color.White.copy(alpha = 0.08f),
        primaryText = Color(0xFFF8FAFC),
        secondaryText = Color(0xFF94A3B8),
        accent = Color(0xFF0A84FF),
        thumbBackground = Color.White.copy(alpha = 0.18f),
    )
} else {
    InspectorPalette(
        sheetBackground = Color(0xFFF5F6F9),
        cardBackground = Color(0xFFFFFFFF),
        recessedBackground = Color(0xFFEBEEF3),
        pillBackground = Color.Black.copy(alpha = 0.06f),
        primaryText = Color(0xFF0F172A),
        secondaryText = Color(0xFF64748B),
        accent = Color(0xFF007AFF),
        thumbBackground = Color(0xFFFFFFFF),
    )
}

private enum class TokenEditMode {
    EditToken,
    DetachNode,
    AskAi;

    fun label(isColor: Boolean): String = when (this) {
        EditToken -> if (isColor) "テーマ色を変更" else "トークンを変更"
        DetachNode -> "この要素だけ変更"
        AskAi -> "AIに任せる"
    }
}

private data class AddablePropertySpec(
    val name: String,
    val label: String,
    val createOp: (String) -> RewriteOp,
)

private fun addablePropertiesFor(kind: String): List<AddablePropertySpec> = when (kind) {
    "text-field" -> listOf(
        AddablePropertySpec("font", "フォント") { RewriteOp.SetNodePropLiteral(it, "font", LiteralValue.Keyword("rounded")) },
        AddablePropertySpec("weight", "ウェイト") { RewriteOp.SetNodePropLiteral(it, "weight", LiteralValue.Keyword("medium")) },
        AddablePropertySpec("size", "サイズ") { RewriteOp.SetNodePropLiteral(it, "size", LiteralValue.IntVal(16)) },
        AddablePropertySpec("color", "文字色") { RewriteOp.SetNodePropLiteral(it, "color", LiteralValue.Str("#0F172A")) },
        AddablePropertySpec("placeholder", "プレースホルダ") { RewriteOp.SetNodePropLiteral(it, "placeholder", LiteralValue.Str("Type here")) },
        AddablePropertySpec("align", "テキスト揃え") { RewriteOp.SetNodePropLiteral(it, "align", LiteralValue.Keyword("leading")) },
        AddablePropertySpec("bg", "背景色") { RewriteOp.SetNodePropLiteral(it, "bg", LiteralValue.Str("#FFFFFF")) },
        AddablePropertySpec("padding", "内側余白") { RewriteOp.SetNodePropLiteral(it, "padding", LiteralValue.IntVal(12)) },
        AddablePropertySpec("radius", "角丸") { RewriteOp.SetNodePropLiteral(it, "radius", LiteralValue.IntVal(12)) },
    )
    "text" -> listOf(
        AddablePropertySpec("font", "フォント") { RewriteOp.SetNodePropLiteral(it, "font", LiteralValue.Keyword("rounded")) },
        AddablePropertySpec("weight", "ウェイト") { RewriteOp.SetNodePropLiteral(it, "weight", LiteralValue.Keyword("semibold")) },
        AddablePropertySpec("size", "サイズ") { RewriteOp.SetNodePropLiteral(it, "size", LiteralValue.IntVal(16)) },
        AddablePropertySpec("color", "文字色") { RewriteOp.SetNodePropLiteral(it, "color", LiteralValue.Str("#2563EB")) },
        AddablePropertySpec("icon", "アイコン") { RewriteOp.SetNodePropIcon(it, "icon", ":icon/sparkles") },
        AddablePropertySpec("align", "テキスト揃え") { RewriteOp.SetNodePropLiteral(it, "align", LiteralValue.Keyword("center")) },
        AddablePropertySpec("bg", "背景色") { RewriteOp.SetNodePropLiteral(it, "bg", LiteralValue.Str("#E2E8F0")) },
        AddablePropertySpec("padding", "内側余白") { RewriteOp.SetNodePropLiteral(it, "padding", LiteralValue.IntVal(8)) },
        AddablePropertySpec("radius", "角丸") { RewriteOp.SetNodePropLiteral(it, "radius", LiteralValue.IntVal(8)) },
    )
    "button" -> listOf(
        AddablePropertySpec("font", "フォント") { RewriteOp.SetNodePropLiteral(it, "font", LiteralValue.Keyword("rounded")) },
        AddablePropertySpec("weight", "ウェイト") { RewriteOp.SetNodePropLiteral(it, "weight", LiteralValue.Keyword("semibold")) },
        AddablePropertySpec("size", "サイズ") { RewriteOp.SetNodePropLiteral(it, "size", LiteralValue.IntVal(16)) },
        AddablePropertySpec("color", "文字色") { RewriteOp.SetNodePropLiteral(it, "color", LiteralValue.Str("#FFFFFF")) },
        AddablePropertySpec("icon", "アイコン") { RewriteOp.SetNodePropIcon(it, "icon", ":icon/copy") },
        AddablePropertySpec("bg", "背景色") { RewriteOp.SetNodePropLiteral(it, "bg", LiteralValue.Str("#2563EB")) },
        AddablePropertySpec("padding", "内側余白") { RewriteOp.SetNodePropLiteral(it, "padding", LiteralValue.IntVal(12)) },
        AddablePropertySpec("radius", "角丸") { RewriteOp.SetNodePropLiteral(it, "radius", LiteralValue.IntVal(12)) },
    )
    "vstack", "hstack" -> listOf(
        AddablePropertySpec("gap", "要素間隔") { RewriteOp.SetNodePropLiteral(it, "gap", LiteralValue.IntVal(12)) },
        AddablePropertySpec("padding", "内側余白") { RewriteOp.SetNodePropLiteral(it, "padding", LiteralValue.IntVal(16)) },
        AddablePropertySpec("align", "整列") { RewriteOp.SetNodePropLiteral(it, "align", LiteralValue.Keyword("center")) },
        AddablePropertySpec("bg", "背景色") { RewriteOp.SetNodePropLiteral(it, "bg", LiteralValue.Str("#F1F5F9")) },
        AddablePropertySpec("radius", "角丸") { RewriteOp.SetNodePropLiteral(it, "radius", LiteralValue.IntVal(12)) },
    )
    "box" -> listOf(
        AddablePropertySpec("padding", "内側余白") { RewriteOp.SetNodePropLiteral(it, "padding", LiteralValue.IntVal(12)) },
        AddablePropertySpec("align", "整列") { RewriteOp.SetNodePropLiteral(it, "align", LiteralValue.Keyword("center")) },
        AddablePropertySpec("bg", "背景色") { RewriteOp.SetNodePropLiteral(it, "bg", LiteralValue.Str("#F1F5F9")) },
        AddablePropertySpec("radius", "角丸") { RewriteOp.SetNodePropLiteral(it, "radius", LiteralValue.IntVal(12)) },
    )
    else -> emptyList()
}

/**
 * Half-sheet mobile inspector built with Material3 `ModalBottomSheet`.
 * Strictly obeys all 5 UI design rules: zero borders, zero stacked subtext,
 * zero colored text on same-color tint, zero unnecessary parentheses, essential info only.
 */
@Composable
fun RefinelInspectorSheet(
    uiState: RefinelUiState,
    client: RefinelDevClient,
    onDismiss: () -> Unit,
) {
    val isDark = resolveActiveDarkTheme(uiState.colorSchemeOverride)
    val palette = remember(isDark) { inspectorPalette(isDark) }
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = false)

    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = sheetState,
        containerColor = palette.sheetBackground,
        contentColor = palette.primaryText,
        scrimColor = Color.Black.copy(alpha = 0.22f),
    ) {
        val snapshot = uiState.snapshot
        val selectedNode = uiState.selectedNode

        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(bottom = 24.dp),
        ) {
            // Header bar
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 16.dp, vertical = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                BasicText(
                    text = selectedNode?.id ?: "Inspector",
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    style = TextStyle(
                        fontSize = 15.sp,
                        fontWeight = FontWeight.SemiBold,
                        fontFamily = if (selectedNode != null) FontFamily.Monospace else FontFamily.Default,
                        color = palette.primaryText,
                    ),
                    modifier = Modifier.weight(1f),
                )

                if (selectedNode != null) {
                    AddPropertyButton(node = selectedNode, client = client, palette = palette)
                }

                Box(
                    modifier = Modifier
                        .size(28.dp)
                        .clip(CircleShape)
                        .background(palette.pillBackground)
                        .clickable(onClick = onDismiss),
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(
                        imageVector = Icons.Rounded.Close,
                        contentDescription = "閉じる",
                        tint = palette.secondaryText,
                        modifier = Modifier.size(15.dp),
                    )
                }
            }

            if (snapshot != null) {
                // Horizontal hierarchy strip
                val flatNodes = remember(snapshot.tree) { snapshot.tree.flattenedNodes() }
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .horizontalScroll(rememberScrollState())
                        .padding(horizontal = 16.dp, vertical = 8.dp),
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    flatNodes.forEach { item ->
                        val isSelected = uiState.selectedNodeId == item.node.id
                        Box(
                            modifier = Modifier
                                .shadow(if (isSelected) 3.dp else 1.dp, RoundedCornerShape(8.dp))
                                .clip(RoundedCornerShape(8.dp))
                                .background(if (isSelected) palette.accent else palette.cardBackground)
                                .clickable { client.selectNode(item.node.id) }
                                .padding(horizontal = 10.dp, vertical = 6.dp),
                        ) {
                            BasicText(
                                text = item.node.id,
                                maxLines = 1,
                                style = TextStyle(
                                    fontSize = 11.sp,
                                    fontWeight = if (isSelected) FontWeight.SemiBold else FontWeight.Medium,
                                    fontFamily = FontFamily.Monospace,
                                    color = if (isSelected) Color.White else palette.primaryText,
                                ),
                            )
                        }
                    }
                }

                // Scrollable property cards
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .verticalScroll(rememberScrollState())
                        .padding(horizontal = 16.dp, vertical = 6.dp),
                    verticalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    if (selectedNode != null) {
                        if (selectedNode.kind == "vstack" || selectedNode.kind == "hstack") {
                            StackAxisToggleCard(
                                node = selectedNode,
                                client = client,
                                palette = palette,
                            )
                        }

                        val orderedProps = remember(selectedNode) { prioritizedProps(selectedNode) }
                        if (orderedProps.isEmpty()) {
                            Box(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .clip(RoundedCornerShape(12.dp))
                                    .background(palette.cardBackground)
                                    .padding(14.dp),
                            ) {
                                BasicText(
                                    text = "プロパティなし",
                                    style = TextStyle(fontSize = 12.sp, color = palette.secondaryText),
                                )
                            }
                        } else {
                            orderedProps.forEach { prop ->
                                PropertyEditorCard(
                                    node = selectedNode,
                                    prop = prop,
                                    tokens = snapshot.tokens,
                                    uiState = uiState,
                                    client = client,
                                    isDark = isDark,
                                    palette = palette,
                                )
                            }
                        }

                        NodeAiRequestCard(
                            node = selectedNode,
                            client = client,
                            palette = palette,
                        )
                    } else {
                        Box(
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(vertical = 32.dp),
                            contentAlignment = Alignment.Center,
                        ) {
                            BasicText(
                                text = "要素を選択",
                                style = TextStyle(
                                    fontSize = 14.sp,
                                    fontWeight = FontWeight.Medium,
                                    color = palette.secondaryText,
                                ),
                            )
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun AddPropertyButton(
    node: RenderNode,
    client: RefinelDevClient,
    palette: InspectorPalette,
) {
    var expanded by remember { mutableStateOf(false) }
    val existing = remember(node.props) { node.props.map { it.name }.toSet() }
    val candidates = remember(node.kind, existing) {
        addablePropertiesFor(node.kind).filterNot { existing.contains(it.name) }
    }

    Box {
        Row(
            modifier = Modifier
                .clip(CircleShape)
                .background(palette.pillBackground)
                .clickable(enabled = candidates.isNotEmpty()) { expanded = true }
                .padding(horizontal = 10.dp, vertical = 6.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            Icon(
                imageVector = Icons.Rounded.Add,
                contentDescription = null,
                tint = palette.primaryText,
                modifier = Modifier.size(13.dp),
            )
            BasicText(
                text = "追加",
                style = TextStyle(
                    fontSize = 12.sp,
                    fontWeight = FontWeight.SemiBold,
                    color = palette.primaryText,
                ),
            )
        }

        DropdownMenu(
            expanded = expanded,
            onDismissRequest = { expanded = false },
            containerColor = palette.cardBackground,
        ) {
            candidates.forEach { spec ->
                DropdownMenuItem(
                    text = { Text(spec.label, color = palette.primaryText, fontSize = 13.sp) },
                    onClick = {
                        expanded = false
                        client.commitEdit(listOf(spec.createOp(node.id)))
                    },
                )
            }
        }
    }
}

@Composable
private fun StackAxisToggleCard(
    node: RenderNode,
    client: RefinelDevClient,
    palette: InspectorPalette,
) {
    val isHorizontal = node.kind == "hstack"
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .shadow(2.dp, RoundedCornerShape(12.dp))
            .clip(RoundedCornerShape(12.dp))
            .background(palette.cardBackground)
            .padding(12.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        BasicText(
            text = "並び方向",
            style = TextStyle(
                fontSize = 14.sp,
                fontWeight = FontWeight.SemiBold,
                color = palette.primaryText,
            ),
        )

        SegmentedPillBar(
            options = listOf("vstack" to "縦並び", "hstack" to "横並び"),
            selectedKey = if (isHorizontal) "hstack" else "vstack",
            palette = palette,
            onSelect = { next ->
                if (next != node.kind) {
                    client.toggleStackAxis(node.id)
                }
            },
        )
    }
}

@Composable
private fun PropertyEditorCard(
    node: RenderNode,
    prop: ResolvedProp,
    tokens: TokensSnapshot,
    uiState: RefinelUiState,
    client: RefinelDevClient,
    isDark: Boolean,
    palette: InspectorPalette,
) {
    val effectiveValue = uiState.effectiveValue(node.id, prop)
    val canRemove = remember(node.kind, prop.name) {
        when {
            prop.name == "on-tap" -> false
            node.kind == "text" && prop.name == "value" -> false
            node.kind == "button" && prop.name == "label" -> false
            node.kind == "text-field" && prop.name == "bind" -> false
            else -> true
        }
    }

    Column(
        modifier = Modifier
            .fillMaxWidth()
            .shadow(2.dp, RoundedCornerShape(12.dp))
            .clip(RoundedCornerShape(12.dp))
            .background(palette.cardBackground)
            .padding(12.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            BasicText(
                text = propertyDisplayTitle(prop.name),
                style = TextStyle(
                    fontSize = 14.sp,
                    fontWeight = FontWeight.SemiBold,
                    color = palette.primaryText,
                ),
            )

            ProvenancePill(
                provenance = prop.provenance,
                tokens = tokens,
                palette = palette,
            )

            Spacer(modifier = Modifier.weight(1f))

            if (canRemove) {
                Box(
                    modifier = Modifier
                        .size(26.dp)
                        .clip(CircleShape)
                        .background(palette.pillBackground)
                        .clickable {
                            client.commitEdit(listOf(RewriteOp.RemoveNodeProp(node.id, prop.name)))
                        },
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(
                        imageVector = Icons.Rounded.Delete,
                        contentDescription = "削除",
                        tint = palette.secondaryText,
                        modifier = Modifier.size(13.dp),
                    )
                }
            }
        }

        when (val prov = prop.provenance) {
            is PropProvenance.Literal -> LiteralPropertyEditor(
                node = node,
                prop = prop,
                effectiveValue = effectiveValue,
                tokens = tokens,
                client = client,
                isDark = isDark,
                palette = palette,
            )
            is PropProvenance.Token -> TokenPropertyEditor(
                node = node,
                prop = prop,
                provenance = prov,
                effectiveValue = effectiveValue,
                tokens = tokens,
                uiState = uiState,
                client = client,
                isDark = isDark,
                palette = palette,
            )
            is PropProvenance.Expression -> ExpressionPropertyEditor(
                node = node,
                prop = prop,
                source = prov.source,
                client = client,
                palette = palette,
            )
        }
    }
}

@Composable
private fun ProvenancePill(
    provenance: PropProvenance,
    tokens: TokensSnapshot,
    palette: InspectorPalette,
) {
    when (provenance) {
        is PropProvenance.Literal -> {
            DotPill(dotColor = Color(0xFF22C55E), label = "直接値", monospace = false, palette = palette)
        }
        is PropProvenance.Token -> {
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                DotPill(dotColor = palette.accent, label = provenance.tokenName, monospace = true, palette = palette)
                if (provenance.category != "color") {
                    val count = tokens.usageCount(provenance.tokenRef, provenance.category, provenance.tokenName)
                    if (count != null && count > 0) {
                        NeutralPill(label = "${count}箇所", palette = palette)
                    }
                }
            }
        }
        is PropProvenance.Expression -> {
            DotPill(dotColor = Color(0xFFF97316), label = "式", monospace = false, palette = palette)
        }
    }
}

@Composable
private fun DotPill(
    dotColor: Color,
    label: String,
    monospace: Boolean,
    palette: InspectorPalette,
) {
    Row(
        modifier = Modifier
            .clip(CircleShape)
            .background(palette.pillBackground)
            .padding(horizontal = 7.dp, vertical = 3.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(5.dp),
    ) {
        Box(
            modifier = Modifier
                .size(6.dp)
                .clip(CircleShape)
                .background(dotColor),
        )
        BasicText(
            text = label,
            style = TextStyle(
                fontSize = 11.sp,
                fontWeight = FontWeight.Medium,
                fontFamily = if (monospace) FontFamily.Monospace else FontFamily.Default,
                color = palette.secondaryText,
            ),
        )
    }
}

@Composable
private fun NeutralPill(
    label: String,
    palette: InspectorPalette,
    emphasized: Boolean = false,
) {
    Box(
        modifier = Modifier
            .clip(CircleShape)
            .background(palette.pillBackground)
            .padding(horizontal = 7.dp, vertical = 3.dp),
    ) {
        BasicText(
            text = label,
            style = TextStyle(
                fontSize = 11.sp,
                fontWeight = if (emphasized) FontWeight.SemiBold else FontWeight.Medium,
                color = if (emphasized) palette.primaryText else palette.secondaryText,
            ),
        )
    }
}

@Composable
private fun LiteralPropertyEditor(
    node: RenderNode,
    prop: ResolvedProp,
    effectiveValue: ResolvedPropValue,
    tokens: TokensSnapshot,
    client: RefinelDevClient,
    isDark: Boolean,
    palette: InspectorPalette,
) {
    when {
        prop.name == "font" -> FontPropertyEditor(node.id, prop.name, effectiveValue, client, palette)
        prop.name == "weight" -> WeightPropertyEditor(node.id, prop.name, effectiveValue, client, palette)
        prop.name == "color" || prop.name == "bg" -> LiteralColorEditor(node.id, prop.name, effectiveValue, tokens, client, isDark, palette)
        prop.name == "icon" || effectiveValue is ResolvedPropValue.Icon -> IconPickerEditor(node.id, prop.name, effectiveValue, client, palette)
        isNumericProperty(prop.name) || effectiveValue is ResolvedPropValue.Number -> NumericPropertyEditor(
            nodeId = node.id,
            propName = prop.name,
            effectiveValue = effectiveValue,
            tokens = tokens,
            client = client,
            palette = palette,
        )
        prop.name == "align" -> AlignPillEditor(node.id, node.kind, prop.name, effectiveValue, client, palette)
        effectiveValue is ResolvedPropValue.Str -> LiteralStringEditor(node.id, prop.name, effectiveValue.value, client, palette)
        effectiveValue is ResolvedPropValue.Bool -> {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                BasicText("有効", style = TextStyle(fontSize = 12.sp, color = palette.primaryText))
                Spacer(Modifier.weight(1f))
                Switch(
                    checked = effectiveValue.value,
                    onCheckedChange = { checked ->
                        client.setLiveNodePropOverride(node.id, prop.name, ResolvedPropValue.Bool(checked), broadcast = true)
                        client.commitEdit(listOf(RewriteOp.SetNodePropLiteral(node.id, prop.name, LiteralValue.BoolVal(checked))))
                    },
                )
            }
        }
        effectiveValue is ResolvedPropValue.Action -> {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                Icon(Icons.Rounded.Bolt, contentDescription = null, tint = palette.secondaryText, modifier = Modifier.size(14.dp))
                BasicText(
                    text = effectiveValue.name,
                    style = TextStyle(fontSize = 12.sp, fontFamily = FontFamily.Monospace, color = palette.primaryText),
                )
            }
        }
        effectiveValue is ResolvedPropValue.StateBind -> {
            BasicText(
                text = effectiveValue.stateName,
                style = TextStyle(fontSize = 12.sp, fontFamily = FontFamily.Monospace, color = palette.primaryText),
            )
        }
        else -> Unit
    }
}

@Composable
private fun FontPropertyEditor(
    nodeId: String,
    propName: String,
    effectiveValue: ResolvedPropValue,
    client: RefinelDevClient,
    palette: InspectorPalette,
) {
    val presets = remember {
        listOf("system" to "System", "rounded" to "Rounded", "serif" to "Serif", "mono" to "Mono")
    }
    val customFonts = remember {
        listOf("Helvetica Neue", "Avenir Next", "Georgia", "Futura", "Menlo")
    }
    val activePreset = (effectiveValue as? ResolvedPropValue.Keyword)?.let { kw ->
        when (RefinelTypography.normalizeKeyword(kw.value)?.lowercase()) {
            "default", "system" -> "system"
            "rounded" -> "rounded"
            "serif" -> "serif"
            "mono", "monospaced" -> "mono"
            else -> null
        }
    }
    val activeCustom = (effectiveValue as? ResolvedPropValue.Str)?.value?.trim()?.takeIf { it.isNotEmpty() }
    var customDraft by remember(nodeId, activeCustom) { mutableStateOf(activeCustom.orEmpty()) }

    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        SegmentedPillBar(
            options = presets,
            selectedKey = activePreset,
            palette = palette,
            onSelect = { kw ->
                customDraft = ""
                client.setLiveNodePropOverride(nodeId, propName, ResolvedPropValue.Keyword(kw), broadcast = true)
                client.commitEdit(listOf(RewriteOp.SetNodePropLiteral(nodeId, propName, LiteralValue.Keyword(kw))))
            },
        )

        Row(
            modifier = Modifier
                .fillMaxWidth()
                .horizontalScroll(rememberScrollState()),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            customFonts.forEach { family ->
                val isSelected = activeCustom == family
                Box(
                    modifier = Modifier
                        .clip(CircleShape)
                        .background(if (isSelected) palette.accent else palette.pillBackground)
                        .clickable {
                            customDraft = family
                            client.setLiveNodePropOverride(nodeId, propName, ResolvedPropValue.Str(family), broadcast = true)
                            client.commitEdit(listOf(RewriteOp.SetNodePropLiteral(nodeId, propName, LiteralValue.Str(family))))
                        }
                        .padding(horizontal = 10.dp, vertical = 6.dp),
                ) {
                    BasicText(
                        text = family,
                        style = TextStyle(
                            fontSize = 11.sp,
                            fontWeight = if (isSelected) FontWeight.SemiBold else FontWeight.Medium,
                            color = if (isSelected) Color.White else palette.primaryText,
                        ),
                    )
                }
            }
        }

        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            RecessedInputField(
                value = customDraft,
                onValueChange = { customDraft = it },
                placeholder = "フォント名",
                palette = palette,
                modifier = Modifier.weight(1f),
            )
            val canApply = customDraft.trim().isNotEmpty() && customDraft.trim() != activeCustom
            Box(
                modifier = Modifier
                    .clip(RoundedCornerShape(8.dp))
                    .background(if (canApply) palette.accent else palette.pillBackground)
                    .clickable(enabled = canApply) {
                        val name = customDraft.trim()
                        client.setLiveNodePropOverride(nodeId, propName, ResolvedPropValue.Str(name), broadcast = true)
                        client.commitEdit(listOf(RewriteOp.SetNodePropLiteral(nodeId, propName, LiteralValue.Str(name))))
                    }
                    .padding(horizontal = 12.dp, vertical = 7.dp),
            ) {
                BasicText(
                    text = "適用",
                    style = TextStyle(
                        fontSize = 12.sp,
                        fontWeight = FontWeight.SemiBold,
                        color = if (canApply) Color.White else palette.secondaryText,
                    ),
                )
            }
        }
    }
}

@Composable
private fun WeightPropertyEditor(
    nodeId: String,
    propName: String,
    effectiveValue: ResolvedPropValue,
    client: RefinelDevClient,
    palette: InspectorPalette,
) {
    val weights = remember {
        listOf(
            "light" to "Light",
            "regular" to "Regular",
            "medium" to "Medium",
            "semibold" to "Semibold",
            "bold" to "Bold",
            "black" to "Black",
        )
    }
    val currentKw = (effectiveValue as? ResolvedPropValue.Keyword)?.let {
        RefinelTypography.normalizeKeyword(it.value)?.lowercase()
    } ?: "regular"
    val currentIndex = weights.indexOfFirst { it.first == currentKw }.let { if (it >= 0) it else 1 }
    var sliderPos by remember(currentIndex) { mutableFloatStateOf(currentIndex.toFloat()) }

    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Slider(
            value = sliderPos,
            valueRange = 0f..(weights.lastIndex.toFloat()),
            onValueChange = { next ->
                sliderPos = next
                client.setDragLock(true)
                val idx = next.roundToInt().coerceIn(0, weights.lastIndex)
                client.setLiveNodePropOverride(
                    nodeId = nodeId,
                    prop = propName,
                    value = ResolvedPropValue.Keyword(weights[idx].first),
                    broadcast = true,
                )
            },
            onValueChangeFinished = {
                val idx = sliderPos.roundToInt().coerceIn(0, weights.lastIndex)
                val kw = weights[idx].first
                client.commitEdit(listOf(RewriteOp.SetNodePropLiteral(nodeId, propName, LiteralValue.Keyword(kw))))
                client.setDragLock(false)
            },
            colors = SliderDefaults.colors(
                thumbColor = Color.White,
                activeTrackColor = palette.accent,
                inactiveTrackColor = palette.pillBackground,
            ),
        )

        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
            weights.chunked(3).forEach { rowItems ->
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    rowItems.forEach { (kw, label) ->
                        val isSelected = kw == currentKw
                        Box(
                            modifier = Modifier
                                .weight(1f)
                                .clip(RoundedCornerShape(8.dp))
                                .background(if (isSelected) palette.accent else palette.pillBackground)
                                .clickable {
                                    client.setLiveNodePropOverride(nodeId, propName, ResolvedPropValue.Keyword(kw), broadcast = true)
                                    client.commitEdit(listOf(RewriteOp.SetNodePropLiteral(nodeId, propName, LiteralValue.Keyword(kw))))
                                }
                                .padding(vertical = 7.dp),
                            contentAlignment = Alignment.Center,
                        ) {
                            BasicText(
                                text = label,
                                style = TextStyle(
                                    fontSize = 11.sp,
                                    fontWeight = if (isSelected) FontWeight.SemiBold else FontWeight.Medium,
                                    color = if (isSelected) Color.White else palette.primaryText,
                                ),
                            )
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun NumericPropertyEditor(
    nodeId: String,
    propName: String,
    effectiveValue: ResolvedPropValue,
    tokens: TokensSnapshot,
    client: RefinelDevClient,
    palette: InspectorPalette,
) {
    val range = sliderRangeFor(propName)
    val currentVal = ((effectiveValue as? ResolvedPropValue.Number)?.value ?: 16.0).toFloat()
    var sliderVal by remember(nodeId, propName, currentVal) {
        mutableFloatStateOf(currentVal.coerceIn(range.start, range.endInclusive))
    }

    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Slider(
                value = sliderVal,
                valueRange = range,
                onValueChange = { next ->
                    val rounded = next.roundToInt().toFloat()
                    sliderVal = rounded
                    client.setDragLock(true)
                    client.setLiveNodePropOverride(
                        nodeId = nodeId,
                        prop = propName,
                        value = ResolvedPropValue.Number(rounded.toDouble()),
                        broadcast = true,
                    )
                },
                onValueChangeFinished = {
                    val finalVal = sliderVal.roundToInt().toLong()
                    client.commitEdit(
                        listOf(RewriteOp.SetNodePropLiteral(nodeId, propName, LiteralValue.IntVal(finalVal)))
                    )
                    client.setDragLock(false)
                },
                colors = SliderDefaults.colors(
                    thumbColor = Color.White,
                    activeTrackColor = palette.accent,
                    inactiveTrackColor = palette.pillBackground,
                ),
                modifier = Modifier.weight(1f),
            )

            Box(
                modifier = Modifier
                    .clip(RoundedCornerShape(7.dp))
                    .background(palette.pillBackground)
                    .padding(horizontal = 8.dp, vertical = 5.dp),
            ) {
                BasicText(
                    text = "${sliderVal.roundToInt()} pt",
                    style = TextStyle(
                        fontSize = 12.sp,
                        fontFamily = FontFamily.Monospace,
                        color = palette.primaryText,
                    ),
                )
            }
        }

        val suggestedCat = suggestedTokenCategoryFor(propName, tokens)
        if (suggestedCat != null) {
            TokenPickerStrip(
                nodeId = nodeId,
                propName = propName,
                category = suggestedCat,
                activeTokenName = null,
                tokens = tokens,
                isDark = false,
                client = client,
                palette = palette,
            )
        }
    }
}

@Composable
private fun LiteralColorEditor(
    nodeId: String,
    propName: String,
    effectiveValue: ResolvedPropValue,
    tokens: TokensSnapshot,
    client: RefinelDevClient,
    isDark: Boolean,
    palette: InspectorPalette,
) {
    val currentHex = extractHex(effectiveValue, isDark) ?: "#2563EB"
    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
        if (tokens.colors.isNotEmpty()) {
            TokenPickerStrip(
                nodeId = nodeId,
                propName = propName,
                category = TokenCategory.Color,
                activeTokenName = null,
                tokens = tokens,
                isDark = isDark,
                client = client,
                palette = palette,
            )
        }
        BorderlessColorControl(
            hex = currentHex,
            leadingBadge = "カスタム",
            usageCount = null,
            palette = palette,
            onPreviewHex = { hex ->
                client.setDragLock(true)
                client.setLiveNodePropOverride(
                    nodeId = nodeId,
                    prop = propName,
                    value = ResolvedPropValue.Color(light = hex, dark = hex),
                    broadcast = true,
                )
            },
            onCommitHex = { hex ->
                client.commitEdit(listOf(RewriteOp.SetNodePropLiteral(nodeId, propName, LiteralValue.Str(hex))))
                client.setDragLock(false)
            },
        )
    }
}

@Composable
private fun IconPickerEditor(
    nodeId: String,
    propName: String,
    effectiveValue: ResolvedPropValue,
    client: RefinelDevClient,
    palette: InspectorPalette,
) {
    val currentIcon = when (effectiveValue) {
        is ResolvedPropValue.Icon -> RefinelIcons.normalize(effectiveValue.name)
        is ResolvedPropValue.Keyword -> RefinelIcons.normalize(effectiveValue.value)
        else -> null
    }
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .horizontalScroll(rememberScrollState()),
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        RefinelIcons.knownNames.forEach { name ->
            val isSelected = name == currentIcon
            Row(
                modifier = Modifier
                    .clip(CircleShape)
                    .background(if (isSelected) palette.accent else palette.pillBackground)
                    .clickable {
                        client.setLiveNodePropOverride(nodeId, propName, ResolvedPropValue.Icon(name), broadcast = true)
                        client.commitEdit(listOf(RewriteOp.SetNodePropIcon(nodeId, propName, ":icon/$name")))
                    }
                    .padding(horizontal = 9.dp, vertical = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(5.dp),
            ) {
                Icon(
                    imageVector = RefinelIcons.vectorFor(name),
                    contentDescription = null,
                    tint = if (isSelected) Color.White else palette.primaryText,
                    modifier = Modifier.size(13.dp),
                )
                BasicText(
                    text = name,
                    style = TextStyle(
                        fontSize = 11.sp,
                        fontFamily = FontFamily.Monospace,
                        fontWeight = if (isSelected) FontWeight.SemiBold else FontWeight.Medium,
                        color = if (isSelected) Color.White else palette.primaryText,
                    ),
                )
            }
        }
    }
}

@Composable
private fun AlignPillEditor(
    nodeId: String,
    nodeKind: String,
    propName: String,
    effectiveValue: ResolvedPropValue,
    client: RefinelDevClient,
    palette: InspectorPalette,
) {
    val options = remember(nodeKind) {
        when (nodeKind) {
            "vstack", "text", "text-field" -> listOf("leading", "center", "trailing")
            "hstack" -> listOf("top", "center", "bottom")
            "box" -> listOf("center", "leading", "trailing", "top", "bottom")
            else -> listOf("center")
        }
    }
    val current = (effectiveValue as? ResolvedPropValue.Keyword)?.let {
        RefinelTypography.normalizeKeyword(it.value)?.lowercase()
    } ?: "center"
    SegmentedPillBar(
        options = options.map { it to it },
        selectedKey = current,
        palette = palette,
        onSelect = { opt ->
            client.setLiveNodePropOverride(nodeId, propName, ResolvedPropValue.Keyword(opt), broadcast = true)
            client.commitEdit(listOf(RewriteOp.SetNodePropLiteral(nodeId, propName, LiteralValue.Keyword(opt))))
        },
    )
}

@Composable
private fun LiteralStringEditor(
    nodeId: String,
    propName: String,
    currentValue: String,
    client: RefinelDevClient,
    palette: InspectorPalette,
) {
    var draft by remember(nodeId, propName, currentValue) { mutableStateOf(currentValue) }
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
        RecessedInputField(
            value = draft,
            onValueChange = { next ->
                draft = next
                client.setLiveNodePropOverride(nodeId, propName, ResolvedPropValue.Str(next), broadcast = true)
            },
            placeholder = "テキスト",
            palette = palette,
            modifier = Modifier.weight(1f),
        )
        Box(
            modifier = Modifier
                .clip(RoundedCornerShape(8.dp))
                .background(palette.pillBackground)
                .clickable {
                    client.commitEdit(listOf(RewriteOp.SetNodePropLiteral(nodeId, propName, LiteralValue.Str(draft))))
                }
                .padding(horizontal = 10.dp, vertical = 7.dp),
        ) {
            BasicText(
                text = "適用",
                style = TextStyle(fontSize = 12.sp, fontWeight = FontWeight.SemiBold, color = palette.primaryText),
            )
        }
    }
}

@Composable
private fun TokenPropertyEditor(
    node: RenderNode,
    prop: ResolvedProp,
    provenance: PropProvenance.Token,
    effectiveValue: ResolvedPropValue,
    tokens: TokensSnapshot,
    uiState: RefinelUiState,
    client: RefinelDevClient,
    isDark: Boolean,
    palette: InspectorPalette,
) {
    var mode by remember(node.id, prop.name) { mutableStateOf(TokenEditMode.EditToken) }
    val isColor = provenance.category == "color"

    SegmentedPillBar(
        options = TokenEditMode.entries.map { it.name to it.label(isColor) },
        selectedKey = mode.name,
        palette = palette,
        onSelect = { selected ->
            mode = TokenEditMode.valueOf(selected)
        },
    )

    when (mode) {
        TokenEditMode.EditToken -> {
            if (isColor) {
                val pair = uiState.effectiveColorToken(provenance.tokenName)
                    ?: RefinelColorPair(light = "#2563EB", dark = "#60A5FA")
                val activeHex = if (isDark) pair.dark else pair.light
                val usageCount = tokens.usageCount(provenance.tokenRef, provenance.category, provenance.tokenName)

                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    BorderlessColorControl(
                        hex = activeHex,
                        leadingBadge = if (isDark) "Dark" else "Light",
                        usageCount = usageCount,
                        palette = palette,
                        onPreviewHex = { hex ->
                            val nextLight = if (isDark) pair.light else hex
                            val nextDark = if (isDark) hex else pair.dark
                            client.setDragLock(true)
                            client.setLiveColorTokenOverride(
                                name = provenance.tokenName,
                                light = nextLight,
                                dark = nextDark,
                                broadcast = true,
                            )
                        },
                        onCommitHex = { hex ->
                            client.commitEdit(
                                listOf(
                                    RewriteOp.UpdateColorToken(
                                        name = provenance.tokenName,
                                        light = if (isDark) null else hex,
                                        dark = if (isDark) hex else null,
                                    )
                                )
                            )
                            client.setDragLock(false)
                        },
                    )

                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        ColorSwatchPill(label = "Light", hex = pair.light, active = !isDark, palette = palette)
                        ColorSwatchPill(label = "Dark", hex = pair.dark, active = isDark, palette = palette)
                    }
                }
            } else {
                val category = TokenCategory.fromWire(provenance.category)
                if (category == TokenCategory.Space || category == TokenCategory.Radius) {
                    val range = if (category == TokenCategory.Space) 0f..64f else 0f..40f
                    val currentVal = (uiState.effectiveNumberToken(category, provenance.tokenName)
                        ?: (effectiveValue as? ResolvedPropValue.Number)?.value ?: 12.0).toFloat()
                    var sliderVal by remember(provenance.tokenRef, currentVal) {
                        mutableFloatStateOf(currentVal.coerceIn(range.start, range.endInclusive))
                    }
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        Slider(
                            value = sliderVal,
                            valueRange = range,
                            onValueChange = { next ->
                                val rounded = next.roundToInt().toFloat()
                                sliderVal = rounded
                                client.setDragLock(true)
                                client.setLiveNumberTokenOverride(
                                    category = category,
                                    name = provenance.tokenName,
                                    value = rounded.toDouble(),
                                    broadcast = true,
                                )
                            },
                            onValueChangeFinished = {
                                val finalVal = sliderVal.roundToInt().toDouble()
                                client.commitEdit(
                                    listOf(RewriteOp.UpdateNumberToken(category, provenance.tokenName, finalVal))
                                )
                                client.setDragLock(false)
                            },
                            colors = SliderDefaults.colors(
                                thumbColor = Color.White,
                                activeTrackColor = palette.accent,
                                inactiveTrackColor = palette.pillBackground,
                            ),
                            modifier = Modifier.weight(1f),
                        )
                        Box(
                            modifier = Modifier
                                .clip(RoundedCornerShape(7.dp))
                                .background(palette.pillBackground)
                                .padding(horizontal = 8.dp, vertical = 5.dp),
                        ) {
                            BasicText(
                                text = "${sliderVal.roundToInt()} pt",
                                style = TextStyle(fontSize = 12.sp, fontFamily = FontFamily.Monospace, color = palette.primaryText),
                            )
                        }
                    }
                }
            }
        }

        TokenEditMode.DetachNode -> {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                TokenCategory.fromWire(provenance.category)?.let { cat ->
                    TokenPickerStrip(
                        nodeId = node.id,
                        propName = prop.name,
                        category = cat,
                        activeTokenName = provenance.tokenName,
                        tokens = tokens,
                        isDark = isDark,
                        client = client,
                        palette = palette,
                    )
                }
                if (isColor) {
                    val currentHex = extractHex(effectiveValue, isDark) ?: "#2563EB"
                    BorderlessColorControl(
                        hex = currentHex,
                        leadingBadge = "直接指定",
                        usageCount = null,
                        palette = palette,
                        onPreviewHex = { hex ->
                            client.setDragLock(true)
                            client.setLiveNodePropOverride(
                                nodeId = node.id,
                                prop = prop.name,
                                value = ResolvedPropValue.Color(light = hex, dark = hex),
                                broadcast = true,
                            )
                        },
                        onCommitHex = { hex ->
                            client.commitEdit(listOf(RewriteOp.SetNodePropLiteral(node.id, prop.name, LiteralValue.Str(hex))))
                            client.setDragLock(false)
                        },
                    )
                } else {
                    NumericPropertyEditor(
                        nodeId = node.id,
                        propName = prop.name,
                        effectiveValue = effectiveValue,
                        tokens = TokensSnapshot(),
                        client = client,
                        palette = palette,
                    )
                }
            }
        }

        TokenEditMode.AskAi -> {
            AiRequestRow(
                placeholder = "変更内容を入力",
                palette = palette,
                onSend = { note -> client.sendAiRequest(node.id, prop.name, note) },
            )
        }
    }
}

@Composable
private fun ExpressionPropertyEditor(
    node: RenderNode,
    prop: ResolvedProp,
    source: String,
    client: RefinelDevClient,
    palette: InspectorPalette,
) {
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(8.dp))
                .background(palette.recessedBackground)
                .padding(horizontal = 10.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Icon(
                imageVector = Icons.Rounded.Lock,
                contentDescription = null,
                tint = palette.secondaryText,
                modifier = Modifier.size(13.dp),
            )
            BasicText(
                text = source,
                style = TextStyle(
                    fontSize = 12.sp,
                    fontFamily = FontFamily.Monospace,
                    color = palette.primaryText,
                ),
            )
        }

        AiRequestRow(
            placeholder = "AIへの変更依頼を入力",
            palette = palette,
            onSend = { note -> client.sendAiRequest(node.id, prop.name, note) },
        )
    }
}

@Composable
private fun NodeAiRequestCard(
    node: RenderNode,
    client: RefinelDevClient,
    palette: InspectorPalette,
) {
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .shadow(2.dp, RoundedCornerShape(12.dp))
            .clip(RoundedCornerShape(12.dp))
            .background(palette.cardBackground)
            .padding(12.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            Icon(
                imageVector = Icons.Rounded.AutoAwesome,
                contentDescription = null,
                tint = palette.secondaryText,
                modifier = Modifier.size(14.dp),
            )
            BasicText(
                text = "AIに依頼",
                style = TextStyle(fontSize = 12.sp, fontWeight = FontWeight.SemiBold, color = palette.secondaryText),
            )
        }

        AiRequestRow(
            placeholder = "変更内容を入力",
            palette = palette,
            onSend = { note -> client.sendAiRequest(node.id, null, note) },
        )
    }
}

@Composable
private fun AiRequestRow(
    placeholder: String,
    palette: InspectorPalette,
    onSend: (String) -> Unit,
) {
    var note by remember { mutableStateOf("") }
    val canSend = note.trim().isNotEmpty()
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
        RecessedInputField(
            value = note,
            onValueChange = { note = it },
            placeholder = placeholder,
            palette = palette,
            modifier = Modifier.weight(1f),
        )
        Box(
            modifier = Modifier
                .clip(RoundedCornerShape(8.dp))
                .background(if (canSend) palette.accent else palette.pillBackground)
                .clickable(enabled = canSend) {
                    val trimmed = note.trim()
                    if (trimmed.isNotEmpty()) {
                        onSend(trimmed)
                        note = ""
                    }
                }
                .padding(horizontal = 12.dp, vertical = 7.dp),
        ) {
            BasicText(
                text = "送信",
                style = TextStyle(
                    fontSize = 12.sp,
                    fontWeight = FontWeight.SemiBold,
                    color = if (canSend) Color.White else palette.secondaryText,
                ),
            )
        }
    }
}

@Composable
private fun BorderlessColorControl(
    hex: String,
    leadingBadge: String,
    usageCount: Int?,
    palette: InspectorPalette,
    onPreviewHex: (String) -> Unit,
    onCommitHex: (String) -> Unit,
) {
    val rgba = remember(hex) { RefinelRgba.parseHex(hex) ?: RefinelRgba(0.15f, 0.39f, 0.92f) }
    val hsv = remember(rgba) { rgba.toHsv() }
    var hue by remember(hex) { mutableFloatStateOf(hsv[0]) }
    var sat by remember(hex) { mutableFloatStateOf(hsv[1]) }
    var value by remember(hex) { mutableFloatStateOf(hsv[2]) }
    var expanded by remember { mutableStateOf(false) }

    val activeRgba = RefinelRgba.fromHsv(hue, sat, value, rgba.alpha)
    val activeHex = activeRgba.toHexString()

    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(8.dp))
                .background(palette.recessedBackground)
                .clickable { expanded = !expanded }
                .padding(horizontal = 10.dp, vertical = 7.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            NeutralPill(label = leadingBadge, palette = palette, emphasized = true)
            if (usageCount != null && usageCount > 0) {
                NeutralPill(label = "${usageCount}箇所", palette = palette)
            }
            Spacer(modifier = Modifier.weight(1f))
            BasicText(
                text = activeHex,
                style = TextStyle(fontSize = 12.sp, fontFamily = FontFamily.Monospace, color = palette.secondaryText),
            )
            Box(
                modifier = Modifier
                    .size(20.dp)
                    .shadow(2.dp, CircleShape)
                    .clip(CircleShape)
                    .background(activeRgba.toComposeColor()),
            )
        }

        if (expanded) {
            val presets = remember {
                listOf("#2563EB", "#0EA5E9", "#10B981", "#F59E0B", "#EF4444", "#8B5CF6", "#0F172A", "#FFFFFF")
            }
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .horizontalScroll(rememberScrollState()),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                presets.forEach { swatchHex ->
                    Box(
                        modifier = Modifier
                            .size(24.dp)
                            .shadow(2.dp, CircleShape)
                            .clip(CircleShape)
                            .background(parseRefinelHexColor(swatchHex) ?: Color.Gray)
                            .clickable {
                                RefinelRgba.parseHex(swatchHex)?.toHsv()?.let { nextHsv ->
                                    hue = nextHsv[0]
                                    sat = nextHsv[1]
                                    value = nextHsv[2]
                                }
                                onPreviewHex(swatchHex)
                                onCommitHex(swatchHex)
                            },
                    )
                }
            }

            HsvChannelSlider(
                label = "H",
                value = hue,
                range = 0f..360f,
                palette = palette,
                onChange = { next ->
                    hue = next
                    onPreviewHex(RefinelRgba.fromHsv(hue, sat, value, rgba.alpha).toHexString())
                },
                onFinish = {
                    onCommitHex(RefinelRgba.fromHsv(hue, sat, value, rgba.alpha).toHexString())
                },
            )
            HsvChannelSlider(
                label = "S",
                value = sat,
                range = 0f..1f,
                palette = palette,
                onChange = { next ->
                    sat = next
                    onPreviewHex(RefinelRgba.fromHsv(hue, sat, value, rgba.alpha).toHexString())
                },
                onFinish = {
                    onCommitHex(RefinelRgba.fromHsv(hue, sat, value, rgba.alpha).toHexString())
                },
            )
            HsvChannelSlider(
                label = "B",
                value = value,
                range = 0f..1f,
                palette = palette,
                onChange = { next ->
                    value = next
                    onPreviewHex(RefinelRgba.fromHsv(hue, sat, value, rgba.alpha).toHexString())
                },
                onFinish = {
                    onCommitHex(RefinelRgba.fromHsv(hue, sat, value, rgba.alpha).toHexString())
                },
            )
        }
    }
}

@Composable
private fun HsvChannelSlider(
    label: String,
    value: Float,
    range: ClosedFloatingPointRange<Float>,
    palette: InspectorPalette,
    onChange: (Float) -> Unit,
    onFinish: () -> Unit,
) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        BasicText(
            text = label,
            style = TextStyle(fontSize = 11.sp, fontFamily = FontFamily.Monospace, color = palette.secondaryText),
            modifier = Modifier.width(14.dp),
        )
        Slider(
            value = value.coerceIn(range.start, range.endInclusive),
            valueRange = range,
            onValueChange = onChange,
            onValueChangeFinished = onFinish,
            colors = SliderDefaults.colors(
                thumbColor = Color.White,
                activeTrackColor = palette.accent,
                inactiveTrackColor = palette.pillBackground,
            ),
            modifier = Modifier.weight(1f),
        )
    }
}

@Composable
private fun ColorSwatchPill(
    label: String,
    hex: String,
    active: Boolean,
    palette: InspectorPalette,
) {
    Row(
        modifier = Modifier
            .clip(CircleShape)
            .background(palette.pillBackground.copy(alpha = if (active) 1f else 0.6f))
            .padding(horizontal = 8.dp, vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(5.dp),
    ) {
        Box(
            modifier = Modifier
                .size(10.dp)
                .shadow(1.dp, CircleShape)
                .clip(CircleShape)
                .background(parseRefinelHexColor(hex) ?: Color.Gray),
        )
        BasicText(
            text = "$label $hex",
            style = TextStyle(
                fontSize = 11.sp,
                fontFamily = FontFamily.Monospace,
                color = if (active) palette.primaryText else palette.secondaryText,
            ),
        )
    }
}

@Composable
private fun TokenPickerStrip(
    nodeId: String,
    propName: String,
    category: TokenCategory,
    activeTokenName: String?,
    tokens: TokensSnapshot,
    isDark: Boolean,
    client: RefinelDevClient,
    palette: InspectorPalette,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .horizontalScroll(rememberScrollState()),
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        when (category) {
            TokenCategory.Color -> {
                tokens.colors.forEach { tok ->
                    val isCurrent = tok.name == activeTokenName
                    val swatchHex = if (isDark) tok.dark else tok.light
                    Row(
                        modifier = Modifier
                            .clip(CircleShape)
                            .background(if (isCurrent) palette.accent else palette.pillBackground)
                            .clickable {
                                client.commitEdit(
                                    listOf(RewriteOp.SetNodePropToken(nodeId, propName, ":color/${tok.name}"))
                                )
                            }
                            .padding(horizontal = 9.dp, vertical = 5.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(5.dp),
                    ) {
                        Box(
                            modifier = Modifier
                                .size(11.dp)
                                .shadow(1.dp, CircleShape)
                                .clip(CircleShape)
                                .background(parseRefinelHexColor(swatchHex) ?: Color.Gray),
                        )
                        BasicText(
                            text = tok.name,
                            style = TextStyle(
                                fontSize = 11.sp,
                                fontFamily = FontFamily.Monospace,
                                fontWeight = if (isCurrent) FontWeight.SemiBold else FontWeight.Medium,
                                color = if (isCurrent) Color.White else palette.primaryText,
                            ),
                        )
                    }
                }
            }
            TokenCategory.Space -> {
                tokens.spaces.forEach { tok ->
                    val isCurrent = tok.name == activeTokenName
                    Box(
                        modifier = Modifier
                            .clip(CircleShape)
                            .background(if (isCurrent) palette.accent else palette.pillBackground)
                            .clickable {
                                client.commitEdit(
                                    listOf(RewriteOp.SetNodePropToken(nodeId, propName, ":space/${tok.name}"))
                                )
                            }
                            .padding(horizontal = 9.dp, vertical = 5.dp),
                    ) {
                        BasicText(
                            text = "${tok.name} ${tok.value.roundToInt()}",
                            style = TextStyle(
                                fontSize = 11.sp,
                                fontFamily = FontFamily.Monospace,
                                fontWeight = if (isCurrent) FontWeight.SemiBold else FontWeight.Medium,
                                color = if (isCurrent) Color.White else palette.primaryText,
                            ),
                        )
                    }
                }
            }
            TokenCategory.Radius -> {
                tokens.radii.forEach { tok ->
                    val isCurrent = tok.name == activeTokenName
                    Box(
                        modifier = Modifier
                            .clip(CircleShape)
                            .background(if (isCurrent) palette.accent else palette.pillBackground)
                            .clickable {
                                client.commitEdit(
                                    listOf(RewriteOp.SetNodePropToken(nodeId, propName, ":radius/${tok.name}"))
                                )
                            }
                            .padding(horizontal = 9.dp, vertical = 5.dp),
                    ) {
                        BasicText(
                            text = "${tok.name} ${tok.value.roundToInt()}",
                            style = TextStyle(
                                fontSize = 11.sp,
                                fontFamily = FontFamily.Monospace,
                                fontWeight = if (isCurrent) FontWeight.SemiBold else FontWeight.Medium,
                                color = if (isCurrent) Color.White else palette.primaryText,
                            ),
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun SegmentedPillBar(
    options: List<Pair<String, String>>,
    selectedKey: String?,
    palette: InspectorPalette,
    onSelect: (String) -> Unit,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(9.dp))
            .background(palette.recessedBackground)
            .padding(3.dp),
        horizontalArrangement = Arrangement.spacedBy(2.dp),
    ) {
        options.forEach { (key, title) ->
            val isSelected = key == selectedKey
            Box(
                modifier = Modifier
                    .weight(1f)
                    .then(if (isSelected) Modifier.shadow(2.dp, RoundedCornerShape(7.dp)) else Modifier)
                    .clip(RoundedCornerShape(7.dp))
                    .background(if (isSelected) palette.thumbBackground else Color.Transparent)
                    .clickable { onSelect(key) }
                    .padding(horizontal = 6.dp, vertical = 6.dp),
                contentAlignment = Alignment.Center,
            ) {
                BasicText(
                    text = title,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    style = TextStyle(
                        fontSize = 11.sp,
                        fontWeight = if (isSelected) FontWeight.SemiBold else FontWeight.Medium,
                        color = if (isSelected) palette.primaryText else palette.secondaryText,
                    ),
                )
            }
        }
    }
}

@Composable
private fun RecessedInputField(
    value: String,
    onValueChange: (String) -> Unit,
    placeholder: String,
    palette: InspectorPalette,
    modifier: Modifier = Modifier,
) {
    BasicTextField(
        value = value,
        onValueChange = onValueChange,
        singleLine = true,
        textStyle = TextStyle(fontSize = 12.sp, color = palette.primaryText),
        cursorBrush = SolidColor(palette.accent),
        modifier = modifier
            .clip(RoundedCornerShape(8.dp))
            .background(palette.recessedBackground)
            .padding(horizontal = 10.dp, vertical = 8.dp),
        decorationBox = { inner ->
            Box(contentAlignment = Alignment.CenterStart) {
                if (value.isEmpty()) {
                    BasicText(
                        text = placeholder,
                        style = TextStyle(fontSize = 12.sp, color = palette.secondaryText),
                    )
                }
                inner()
            }
        },
    )
}

private fun prioritizedProps(node: RenderNode): List<ResolvedProp> {
    if (node.kind !in setOf("text-field", "text", "button")) return node.props
    val priority = listOf("font", "weight", "size", "color")
    val prioritySet = priority.toSet()
    val head = priority.mapNotNull { name -> node.props.firstOrNull { it.name == name } }
    val tail = node.props.filterNot { prioritySet.contains(it.name) }
    return head + tail
}

private fun propertyDisplayTitle(name: String): String = when (name) {
    "font" -> "フォント"
    "weight" -> "ウェイト"
    "size" -> "サイズ"
    "color" -> "文字色"
    "bg" -> "背景色"
    "padding" -> "内側余白"
    "gap" -> "要素間隔"
    "radius" -> "角丸"
    "width" -> "幅"
    "height" -> "高さ"
    "align" -> "整列"
    "placeholder" -> "プレースホルダ"
    "bind" -> "バインド"
    "label" -> "ラベル"
    "value" -> "テキスト"
    "icon" -> "アイコン"
    "on-tap" -> "アクション"
    else -> name
}

private fun isNumericProperty(name: String): Boolean =
    name in setOf("size", "padding", "gap", "radius", "width", "height")

private fun sliderRangeFor(propName: String): ClosedFloatingPointRange<Float> = when (propName) {
    "size" -> 8f..72f
    "padding", "gap" -> 0f..64f
    "radius" -> 0f..40f
    "width", "height" -> 0f..400f
    else -> 0f..100f
}

private fun suggestedTokenCategoryFor(propName: String, tokens: TokensSnapshot): TokenCategory? = when (propName) {
    "bg", "color" -> if (tokens.colors.isNotEmpty()) TokenCategory.Color else null
    "padding", "gap" -> if (tokens.spaces.isNotEmpty()) TokenCategory.Space else null
    "radius" -> if (tokens.radii.isNotEmpty()) TokenCategory.Radius else null
    else -> null
}

private fun extractHex(value: ResolvedPropValue, isDark: Boolean): String? = when (value) {
    is ResolvedPropValue.Color -> if (isDark) value.dark else value.light
    is ResolvedPropValue.Str -> value.value
    else -> null
}
