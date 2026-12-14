package dev.refinel.devkit

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Contrast
import androidx.compose.material.icons.rounded.DarkMode
import androidx.compose.material.icons.rounded.Inventory2
import androidx.compose.material.icons.rounded.LightMode
import androidx.compose.material.icons.rounded.Redo
import androidx.compose.material.icons.rounded.Undo
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.refinel.devkit.capabilities.AndroidClipboardCapability
import dev.refinel.devkit.capabilities.AndroidHapticsCapability
import dev.refinel.devkit.capabilities.CompositeCapabilityExecutor
import dev.refinel.devkit.inspector.RefinelInspectorSheet
import dev.refinel.devkit.protocol.VariantSnapshot
import dev.refinel.devkit.renderer.RefinelNodeRenderer
import dev.refinel.devkit.renderer.resolveActiveDarkTheme
import dev.refinel.devkit.transport.RefinelColorSchemePreference
import dev.refinel.devkit.transport.RefinelConnectionState
import dev.refinel.devkit.transport.RefinelDevClient
import dev.refinel.devkit.transport.RefinelUiState

/**
 * Root developer-mode Jetpack Compose view embedded into a thin Android dev app.
 * Connects to `refinel-server` over WebSocket (`ws://<host>:4190/ws`), renders live S-expr UI
 * at 60fps, syncs selection & `PreviewPatch` with PC GPUI Studio, and provides a screen-edge
 * floating Edit Mode switch + `ModalBottomSheet` half-sheet inspector + Comparison Mode.
 */
@Composable
fun RefinelDevRoot(
    wsUrl: String = "ws://10.0.2.2:4190/ws",
    modifier: Modifier = Modifier,
) {
    val context = LocalContext.current
    val client = remember(wsUrl, context) {
        val realExecutor = CompositeCapabilityExecutor(
            listOf(
                AndroidClipboardCapability(context),
                AndroidHapticsCapability(context),
            )
        )
        RefinelDevClient(wsUrl = wsUrl, realCapabilityExecutor = realExecutor)
    }
    RefinelDevRoot(client = client, modifier = modifier)
}

@Composable
fun RefinelDevRoot(
    client: RefinelDevClient,
    modifier: Modifier = Modifier,
) {
    val uiState by client.state.collectAsState()
    val isDark = resolveActiveDarkTheme(uiState.colorSchemeOverride)
    val hudSurface = if (isDark) Color(0xEB1F222A) else Color(0xEBF8F9FB)
    val hudPill = if (isDark) Color.White.copy(alpha = 0.09f) else Color.Black.copy(alpha = 0.06f)
    val hudPrimary = if (isDark) Color(0xFFF8FAFC) else Color(0xFF0F172A)
    val hudSecondary = if (isDark) Color(0xFF94A3B8) else Color(0xFF64748B)
    val accent = if (isDark) Color(0xFF0A84FF) else Color(0xFF007AFF)

    DisposableEffect(client) {
        client.connect()
        onDispose { client.disconnect() }
    }

    Box(
        modifier = modifier
            .fillMaxSize()
            .background(if (isDark) Color(0xFF0F172A) else Color(0xFFF8FAFC)),
    ) {
        // Primary Canvas or Comparison Mode
        when {
            uiState.isComparingVariants -> {
                RefinelComparisonWorkspace(
                    uiState = uiState,
                    client = client,
                    isDark = isDark,
                    accent = accent,
                )
            }
            uiState.snapshot != null -> {
                val snapshot = uiState.snapshot!!
                RefinelNodeRenderer(
                    node = snapshot.tree,
                    uiState = uiState,
                    isRoot = true,
                    allowEditing = true,
                    onSelectNode = { nodeId -> client.selectNode(nodeId) },
                    onInvokeAction = { action, args -> client.invokeAction(action, args) },
                    onSetState = { name, value -> client.setState(name, value) },
                )
            }
            else -> {
                Column(
                    modifier = Modifier.fillMaxSize(),
                    verticalArrangement = Arrangement.spacedBy(12.dp, Alignment.CenterVertically),
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    CircularProgressIndicator(
                        color = accent,
                        strokeWidth = 2.5.dp,
                        modifier = Modifier.size(28.dp),
                    )
                    BasicText(
                        text = uiState.connectionState.label,
                        style = TextStyle(
                            fontSize = 14.sp,
                            fontWeight = FontWeight.Medium,
                            color = hudSecondary,
                        ),
                    )
                }
            }
        }

        // Top-trailing utility HUD (Undo / Redo / Appearance / Mock Capability)
        @Suppress("DEPRECATION")
        Row(
            modifier = Modifier
                .align(Alignment.TopEnd)
                .safeDrawingPadding()
                .padding(top = 10.dp, end = 14.dp)
                .shadow(elevation = 8.dp, shape = CircleShape)
                .clip(CircleShape)
                .background(hudSurface)
                .padding(horizontal = 8.dp, vertical = 6.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            HudIconButton(
                icon = Icons.Rounded.Undo,
                contentDescription = "元に戻す",
                enabled = uiState.canUndo,
                active = false,
                pillColor = hudPill,
                accentColor = accent,
                iconColor = hudPrimary,
                disabledColor = hudSecondary.copy(alpha = 0.45f),
                onClick = { client.undo() },
            )
            HudIconButton(
                icon = Icons.Rounded.Redo,
                contentDescription = "やり直す",
                enabled = uiState.canRedo,
                active = false,
                pillColor = hudPill,
                accentColor = accent,
                iconColor = hudPrimary,
                disabledColor = hudSecondary.copy(alpha = 0.45f),
                onClick = { client.redo() },
            )
            HudIconButton(
                icon = when (uiState.colorSchemeOverride) {
                    RefinelColorSchemePreference.System -> Icons.Rounded.Contrast
                    RefinelColorSchemePreference.Light -> Icons.Rounded.LightMode
                    RefinelColorSchemePreference.Dark -> Icons.Rounded.DarkMode
                },
                contentDescription = uiState.colorSchemeOverride.label,
                enabled = true,
                active = false,
                pillColor = hudPill,
                accentColor = accent,
                iconColor = hudPrimary,
                disabledColor = hudSecondary,
                onClick = { client.cycleColorScheme() },
            )
            HudIconButton(
                icon = Icons.Rounded.Inventory2,
                contentDescription = "モック切替",
                enabled = true,
                active = uiState.mockCapabilitiesEnabled,
                pillColor = hudPill,
                accentColor = accent,
                iconColor = hudPrimary,
                disabledColor = hudSecondary,
                onClick = { client.setMockCapabilitiesEnabled(!uiState.mockCapabilitiesEnabled) },
            )
        }

        // Screen-edge bottom-trailing floating Edit Mode switch (or Comparison dismiss pill)
        Row(
            modifier = Modifier
                .align(Alignment.BottomEnd)
                .safeDrawingPadding()
                .padding(end = 14.dp, bottom = 14.dp)
                .shadow(elevation = 10.dp, shape = CircleShape)
                .clip(CircleShape)
                .background(hudSurface)
                .padding(horizontal = 10.dp, vertical = 6.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Box(
                modifier = Modifier
                    .size(8.dp)
                    .clip(CircleShape)
                    .background(connectionDotColor(uiState.connectionState)),
            )

            if (uiState.isComparingVariants) {
                Box(
                    modifier = Modifier
                        .clip(CircleShape)
                        .background(hudPill)
                        .clickable { client.dismissVariants() }
                        .padding(horizontal = 12.dp, vertical = 6.dp),
                ) {
                    BasicText(
                        text = "比較を閉じる",
                        style = TextStyle(fontSize = 12.sp, fontWeight = FontWeight.SemiBold, color = hudPrimary),
                    )
                }
            } else {
                Row(
                    modifier = Modifier
                        .clip(CircleShape)
                        .background(hudPill)
                        .padding(2.dp),
                    horizontalArrangement = Arrangement.spacedBy(2.dp),
                ) {
                    ModeSwitchSegment(
                        label = "操作",
                        selected = !uiState.isEditMode,
                        isDark = isDark,
                        primaryText = hudPrimary,
                        secondaryText = hudSecondary,
                        onClick = { client.setEditMode(false) },
                    )
                    ModeSwitchSegment(
                        label = "編集",
                        selected = uiState.isEditMode,
                        isDark = isDark,
                        primaryText = hudPrimary,
                        secondaryText = hudSecondary,
                        onClick = { client.setEditMode(true) },
                    )
                }
            }
        }

        // Floating borderless Toast pill
        AnimatedVisibility(
            visible = uiState.lastToast != null,
            enter = fadeIn() + slideInVertically { it / 2 },
            exit = fadeOut() + slideOutVertically { it / 2 },
            modifier = Modifier
                .align(Alignment.BottomCenter)
                .safeDrawingPadding()
                .padding(bottom = 72.dp),
        ) {
            val toastText = uiState.lastToast.orEmpty()
            Row(
                modifier = Modifier
                    .shadow(elevation = 8.dp, shape = CircleShape)
                    .clip(CircleShape)
                    .background(hudSurface)
                    .padding(horizontal = 14.dp, vertical = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(7.dp),
            ) {
                Box(
                    modifier = Modifier
                        .size(7.dp)
                        .clip(CircleShape)
                        .background(Color(0xFF22C55E)),
                )
                BasicText(
                    text = toastText,
                    style = TextStyle(fontSize = 12.sp, fontWeight = FontWeight.Medium, color = hudPrimary),
                )
            }
        }

        // Half-sheet ModalBottomSheet Inspector when a node is selected outside Comparison Mode
        if (!uiState.isComparingVariants && uiState.selectedNodeId != null) {
            RefinelInspectorSheet(
                uiState = uiState,
                client = client,
                onDismiss = { client.selectNode(null) },
            )
        }
    }
}

@Composable
private fun RefinelComparisonWorkspace(
    uiState: RefinelUiState,
    client: RefinelDevClient,
    isDark: Boolean,
    accent: Color,
) {
    val workspaceBg = if (isDark) Color(0xFF14171F) else Color(0xFFECEFF4)
    val cardBg = if (isDark) Color(0xFF1E222B) else Color(0xFFFFFFFF)
    val titleColor = if (isDark) Color(0xFFF8FAFC) else Color(0xFF0F172A)

    Row(
        modifier = Modifier
            .fillMaxSize()
            .background(workspaceBg)
            .safeDrawingPadding()
            .horizontalScroll(rememberScrollState())
            .padding(start = 16.dp, end = 16.dp, top = 64.dp, bottom = 76.dp),
        horizontalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        uiState.variants.forEach { variant ->
            VariantColumnCard(
                variant = variant,
                uiState = uiState,
                client = client,
                cardBackground = cardBg,
                titleColor = titleColor,
                accent = accent,
            )
        }
    }
}

@Composable
private fun VariantColumnCard(
    variant: VariantSnapshot,
    uiState: RefinelUiState,
    client: RefinelDevClient,
    cardBackground: Color,
    titleColor: Color,
    accent: Color,
) {
    Column(
        modifier = Modifier
            .width(300.dp)
            .fillMaxHeight()
            .shadow(elevation = 8.dp, shape = RoundedCornerShape(16.dp))
            .clip(RoundedCornerShape(16.dp))
            .background(cardBackground),
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 16.dp, vertical = 12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            BasicText(
                text = variant.title,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                style = TextStyle(fontSize = 15.sp, fontWeight = FontWeight.SemiBold, color = titleColor),
                modifier = Modifier.weight(1f),
            )
            Spacer(modifier = Modifier.width(8.dp))
            Box(
                modifier = Modifier
                    .shadow(2.dp, CircleShape)
                    .clip(CircleShape)
                    .background(accent)
                    .clickable { client.adoptVariant(variant.id) }
                    .padding(horizontal = 14.dp, vertical = 6.dp),
            ) {
                BasicText(
                    text = "採用",
                    style = TextStyle(fontSize = 13.sp, fontWeight = FontWeight.SemiBold, color = Color.White),
                )
            }
        }

        Box(
            modifier = Modifier
                .weight(1f)
                .fillMaxWidth()
                .padding(horizontal = 8.dp, vertical = 8.dp)
                .clip(RoundedCornerShape(12.dp)),
        ) {
            RefinelNodeRenderer(
                node = variant.snapshot.tree,
                uiState = uiState,
                isRoot = true,
                allowEditing = false,
                onInvokeAction = { action, args ->
                    client.invokeVariantAction(variant.id, action, args)
                },
                onSetState = { name, value ->
                    client.setVariantState(variant.id, name, value)
                },
            )
        }
    }
}

@Composable
private fun HudIconButton(
    icon: androidx.compose.ui.graphics.vector.ImageVector,
    contentDescription: String,
    enabled: Boolean,
    active: Boolean,
    pillColor: Color,
    accentColor: Color,
    iconColor: Color,
    disabledColor: Color,
    onClick: () -> Unit,
) {
    Box(
        modifier = Modifier
            .size(28.dp)
            .clip(CircleShape)
            .background(if (active) accentColor else pillColor)
            .clickable(enabled = enabled, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Icon(
            imageVector = icon,
            contentDescription = contentDescription,
            tint = when {
                active -> Color.White
                enabled -> iconColor
                else -> disabledColor
            },
            modifier = Modifier.size(15.dp),
        )
    }
}

@Composable
private fun ModeSwitchSegment(
    label: String,
    selected: Boolean,
    isDark: Boolean,
    primaryText: Color,
    secondaryText: Color,
    onClick: () -> Unit,
) {
    val thumbBg = if (isDark) Color.White.copy(alpha = 0.18f) else Color.White
    Box(
        modifier = Modifier
            .then(if (selected) Modifier.shadow(2.dp, CircleShape) else Modifier)
            .clip(CircleShape)
            .background(if (selected) thumbBg else Color.Transparent)
            .clickable(onClick = onClick)
            .padding(horizontal = 12.dp, vertical = 5.dp),
    ) {
        BasicText(
            text = label,
            style = TextStyle(
                fontSize = 12.sp,
                fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Medium,
                color = if (selected) primaryText else secondaryText,
            ),
        )
    }
}

private fun connectionDotColor(state: RefinelConnectionState): Color = when (state) {
    RefinelConnectionState.Connected -> Color(0xFF22C55E)
    RefinelConnectionState.Connecting, is RefinelConnectionState.Reconnecting -> Color(0xFFF59E0B)
    RefinelConnectionState.Disconnected -> Color(0xFFEF4444)
}
