package dev.refinel.devkit

import androidx.compose.foundation.background
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.refinel.devkit.capabilities.AndroidClipboardCapability
import dev.refinel.devkit.capabilities.AndroidClockCapability
import dev.refinel.devkit.capabilities.AndroidDeviceUuidCapability
import dev.refinel.devkit.capabilities.AndroidHapticsCapability
import dev.refinel.devkit.capabilities.AndroidStorageCapability
import dev.refinel.devkit.capabilities.AndroidUrlOpenCapability
import dev.refinel.devkit.capabilities.CompositeCapabilityExecutor
import dev.refinel.devkit.renderer.RefinelNodeRenderer
import dev.refinel.devkit.transport.RefinelConnectionState
import dev.refinel.devkit.transport.RefinelDevClient

/**
 * Root Jetpack Compose runtime view embedded into an Android dev app.
 * Connects to `refinel-server` over WebSocket (`ws://<host>:4190/ws`), renders the live app
 * at 60fps with remote `PreviewPatch` updates, and executes native Android capabilities.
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
                AndroidStorageCapability(context),
                AndroidUrlOpenCapability(context),
                AndroidDeviceUuidCapability(),
                AndroidClockCapability(),
            )
        )
        RefinelDevClient(wsUrl = wsUrl, capabilityExecutor = realExecutor)
    }
    RefinelDevRoot(client = client, modifier = modifier)
}

@Composable
fun RefinelDevRoot(
    client: RefinelDevClient,
    modifier: Modifier = Modifier,
) {
    val uiState by client.state.collectAsState()
    val isDark = isSystemInDarkTheme()
    val fallbackBg = if (isDark) Color(0xFF0F172A) else Color(0xFFF8FAFC)
    val statusSurface = if (isDark) Color(0xF0252830) else Color(0xF5FFFFFF)
    val statusPrimary = if (isDark) Color(0xFFF8FAFC) else Color(0xFF0F172A)
    val statusSecondary = if (isDark) Color(0xFF94A3B8) else Color(0xFF64748B)
    val accent = if (isDark) Color(0xFF0A84FF) else Color(0xFF007AFF)

    DisposableEffect(client) {
        client.connect()
        onDispose { client.disconnect() }
    }

    BoxWithConstraints(
        modifier = modifier
            .fillMaxSize()
            .background(fallbackBg),
    ) {
        val vpW = kotlin.math.round(maxWidth.value.toDouble())
        val vpH = kotlin.math.round(maxHeight.value.toDouble())
        var lastSent by remember { mutableStateOf<Pair<Double, Double>?>(null) }
        LaunchedEffect(vpW, vpH, uiState.connectionState.isConnected) {
            if (uiState.connectionState.isConnected && vpW > 0.0 && vpH > 0.0) {
                val next = Pair(vpW, vpH)
                if (lastSent != next) {
                    lastSent = next
                    client.setViewport(vpW, vpH)
                }
            }
        }
        val snapshot = uiState.snapshot
        val assetBaseUrl = remember(client.wsUrl) {
            client.wsUrl
                .replaceFirst("ws://", "http://")
                .replaceFirst("wss://", "https://")
                .removeSuffix("/ws")
        }
        if (snapshot != null) {
            RefinelNodeRenderer(
                node = snapshot.tree,
                uiState = uiState,
                isRoot = true,
                onInvokeAction = { action, args -> client.invokeAction(action, args) },
                onInvokeEvent = { event, sourceId -> client.invokeEvent(event, sourceId) },
                onSetState = { name, value -> client.setState(name, value) },
                assetBaseUrl = assetBaseUrl,
            )

            if (!uiState.connectionState.isConnected) {
                ConnectionStatusPill(
                    connectionState = uiState.connectionState,
                    surfaceColor = statusSurface,
                    textColor = statusPrimary,
                    modifier = Modifier
                        .align(Alignment.TopCenter)
                        .safeDrawingPadding()
                        .padding(top = 12.dp),
                )
            }
        } else {
            Column(
                modifier = Modifier
                    .fillMaxSize()
                    .safeDrawingPadding(),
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
                        color = statusSecondary,
                    ),
                )
            }
        }
    }
}

@Composable
private fun ConnectionStatusPill(
    connectionState: RefinelConnectionState,
    surfaceColor: Color,
    textColor: Color,
    modifier: Modifier = Modifier,
) {
    Row(
        modifier = modifier
            .shadow(elevation = 6.dp, shape = CircleShape)
            .clip(CircleShape)
            .background(surfaceColor)
            .padding(horizontal = 14.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Box(
            modifier = Modifier
                .size(8.dp)
                .clip(CircleShape)
                .background(connectionDotColor(connectionState)),
        )
        BasicText(
            text = connectionState.label,
            style = TextStyle(
                fontSize = 12.sp,
                fontWeight = FontWeight.Medium,
                color = textColor,
            ),
        )
    }
}

private fun connectionDotColor(state: RefinelConnectionState): Color = when (state) {
    RefinelConnectionState.Connected -> Color(0xFF22C55E)
    RefinelConnectionState.Connecting, is RefinelConnectionState.Reconnecting -> Color(0xFFF59E0B)
    RefinelConnectionState.Disconnected -> Color(0xFFEF4444)
}
