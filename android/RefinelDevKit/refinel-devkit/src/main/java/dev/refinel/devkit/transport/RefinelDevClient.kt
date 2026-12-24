package dev.refinel.devkit.transport

import dev.refinel.devkit.capabilities.MockClipboardCapability
import dev.refinel.devkit.capabilities.RefinelCapabilityExecutor
import dev.refinel.devkit.protocol.ClientMessage
import dev.refinel.devkit.protocol.PropProvenance
import dev.refinel.devkit.protocol.RefinelColorPair
import dev.refinel.devkit.protocol.RefinelJson
import dev.refinel.devkit.protocol.RefinelPreviewOverlay
import dev.refinel.devkit.protocol.RenderNode
import dev.refinel.devkit.protocol.ResolvedProp
import dev.refinel.devkit.protocol.ResolvedPropValue
import dev.refinel.devkit.protocol.RuntimeSnapshot
import dev.refinel.devkit.protocol.RuntimeValue
import dev.refinel.devkit.protocol.ServerMessage
import dev.refinel.devkit.protocol.TokenCategory
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.serialization.encodeToString
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import java.util.concurrent.TimeUnit
import kotlin.math.min
import kotlin.math.pow

sealed interface RefinelConnectionState {
    data object Disconnected : RefinelConnectionState
    data object Connecting : RefinelConnectionState
    data object Connected : RefinelConnectionState
    data class Reconnecting(val attempt: Int, val reason: String?) : RefinelConnectionState

    val label: String
        get() = when (this) {
            Disconnected -> "未接続"
            Connecting -> "接続中"
            Connected -> "接続済み"
            is Reconnecting -> "再接続中"
        }

    val isConnected: Boolean
        get() = this is Connected
}

/** Immutable reactive state snapshot observed by the Jetpack Compose runtime at 60fps. */
data class RefinelUiState(
    val snapshot: RuntimeSnapshot? = null,
    val connectionState: RefinelConnectionState = RefinelConnectionState.Disconnected,
    val lastError: String? = null,
    val remotePreviewOverrides: RefinelPreviewOverlay = RefinelPreviewOverlay(),
    val animationReplayTokens: Map<String, Int> = emptyMap(),
) {
    fun animationReplayToken(node: RenderNode): Int {
        val key = node.sourceId ?: node.id
        return animationReplayTokens[key] ?: 0
    }

    fun hasAnimationTrigger(event: String, sourceId: String): Boolean {
        val expected = "$event/$sourceId"
        fun nodeMatches(node: RenderNode): Boolean {
            val value = effectiveProps(node)["animate-on"] as? ResolvedPropValue.Keyword
            return value?.value == expected
        }
        fun walk(node: RenderNode): Boolean =
            nodeMatches(node) || node.children.any(::walk)
        return snapshot?.tree?.let(::walk) ?: false
    }

    private fun remoteColorTokenOverride(name: String): RefinelColorPair? =
        remotePreviewOverrides.colorTokenOverrides[name]
            ?: remotePreviewOverrides.colorTokenOverrides[":color/$name"]
            ?: remotePreviewOverrides.colorTokenOverrides["color/$name"]

    private fun remoteNumberTokenOverride(category: TokenCategory, name: String): Double? {
        val key = "${category.wireValue}/$name"
        return remotePreviewOverrides.numberTokenOverrides[key]
            ?: remotePreviewOverrides.numberTokenOverrides[":$key"]
    }

    /** Resolves a node property merging 60fps remote preview overrides without mutating runtime state. */
    fun effectiveValue(node: RenderNode, prop: ResolvedProp): ResolvedPropValue {
        val nodeId = node.id
        val editableId = node.editableNodeId
        remotePreviewOverrides.nodeOverrides[nodeId]?.get(prop.name)?.let { return it }
        if (editableId != nodeId) {
            remotePreviewOverrides.nodeOverrides[editableId]?.get(prop.name)?.let { return it }
        }
        val prov = prop.provenance
        if (prov is PropProvenance.Token) {
            when (prov.category) {
                "color" -> {
                    remoteColorTokenOverride(prov.tokenName)?.let { pair ->
                        return ResolvedPropValue.Color(light = pair.light, dark = pair.dark)
                    }
                }
                "space" -> {
                    remoteNumberTokenOverride(TokenCategory.Space, prov.tokenName)?.let { v ->
                        return ResolvedPropValue.Number(v)
                    }
                }
                "radius" -> {
                    remoteNumberTokenOverride(TokenCategory.Radius, prov.tokenName)?.let { v ->
                        return ResolvedPropValue.Number(v)
                    }
                }
            }
        }
        return prop.value
    }

    /** Returns effective prop map for a render node with 60fps remote preview overlays. */
    fun effectiveProps(node: RenderNode): Map<String, ResolvedPropValue> {
        val out = LinkedHashMap<String, ResolvedPropValue>()
        for (prop in node.props) {
            out[prop.name] = effectiveValue(node, prop)
        }
        val sourceId = node.sourceId
        if (sourceId != null && sourceId != node.id) {
            remotePreviewOverrides.nodeOverrides[sourceId]?.forEach { (name, value) ->
                out[name] = value
            }
        }
        remotePreviewOverrides.nodeOverrides[node.id]?.forEach { (name, value) ->
            out[name] = value
        }
        return out
    }
}

/**
 * WebSocket transport and 60fps live state controller for the Android Jetpack Compose Refinel runtime.
 * Connects to `refinel-server` (`ws://<host>:4190/ws`) with auto-reconnect, live `PreviewPatch`
 * rendering, runtime action/state dispatch, and native capability execution.
 */
class RefinelDevClient(
    val wsUrl: String = "ws://10.0.2.2:4190/ws",
    val capabilityExecutor: RefinelCapabilityExecutor = MockClipboardCapability(),
    private val okHttpClient: OkHttpClient = defaultOkHttpClient(),
    private val scope: CoroutineScope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate),
    var outgoingMessageHandler: ((ClientMessage) -> Unit)? = null,
) {
    private val _state = MutableStateFlow(RefinelUiState())
    val state: StateFlow<RefinelUiState> = _state.asStateFlow()

    @Volatile
    private var shouldStayConnected: Boolean = false

    @Volatile
    private var activeSocket: WebSocket? = null

    private var reconnectAttempt: Int = 0
    private var reconnectJob: Job? = null

    fun connect() {
        if (shouldStayConnected) return
        shouldStayConnected = true
        reconnectAttempt = 0
        openWebSocket()
    }

    fun disconnect() {
        shouldStayConnected = false
        reconnectJob?.cancel()
        reconnectJob = null
        activeSocket?.close(1000, "client disconnected")
        activeSocket = null
        _state.update {
            it.copy(connectionState = RefinelConnectionState.Disconnected)
        }
    }

    private fun openWebSocket() {
        if (!shouldStayConnected) return
        _state.update {
            it.copy(
                connectionState = if (reconnectAttempt == 0) {
                    RefinelConnectionState.Connecting
                } else {
                    RefinelConnectionState.Reconnecting(reconnectAttempt, null)
                }
            )
        }

        val request = Request.Builder().url(wsUrl).build()
        activeSocket = okHttpClient.newWebSocket(request, object : WebSocketListener() {
            override fun onOpen(webSocket: WebSocket, response: Response) {
                reconnectAttempt = 0
                _state.update { it.copy(connectionState = RefinelConnectionState.Connected) }
            }

            override fun onMessage(webSocket: WebSocket, text: String) {
                scope.launch {
                    runCatching {
                        RefinelJson.decodeFromString<ServerMessage>(text)
                    }.onSuccess { message ->
                        handleServerMessage(message)
                    }.onFailure { err ->
                        _state.update { it.copy(lastError = err.message ?: "decode error") }
                    }
                }
            }

            override fun onClosing(webSocket: WebSocket, code: Int, reason: String) {
                webSocket.close(1000, null)
            }

            override fun onClosed(webSocket: WebSocket, code: Int, reason: String) {
                if (activeSocket === webSocket) {
                    activeSocket = null
                }
                scheduleReconnect(reason.ifBlank { null })
            }

            override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) {
                if (activeSocket === webSocket) {
                    activeSocket = null
                }
                scheduleReconnect(t.message)
            }
        })
    }

    private fun scheduleReconnect(reason: String?) {
        if (!shouldStayConnected) return
        reconnectAttempt += 1
        _state.update {
            it.copy(connectionState = RefinelConnectionState.Reconnecting(reconnectAttempt, reason))
        }
        reconnectJob?.cancel()
        reconnectJob = scope.launch {
            val delayMs = min((500.0 * 1.6.pow((reconnectAttempt - 1).coerceAtLeast(0))).toLong(), 3000L)
            delay(delayMs)
            if (shouldStayConnected) {
                openWebSocket()
            }
        }
    }

    // MARK: - Outgoing Runtime Actions & State Updates

    fun invokeAction(action: String, args: List<RuntimeValue> = emptyList()) {
        sendClientMessage(ClientMessage.InvokeAction(action = action, args = args))
    }

    fun invokeEvent(event: String, sourceId: String) {
        sendClientMessage(ClientMessage.InvokeEvent(event = event, sourceId = sourceId))
    }

    fun setState(name: String, value: RuntimeValue) {
        sendClientMessage(ClientMessage.SetState(name = name, value = value))
    }

    fun setViewport(width: Double, height: Double) {
        if (!width.isFinite() || !height.isFinite() || width <= 0.0 || height <= 0.0) return
        sendClientMessage(ClientMessage.SetViewport(width = width, height = height))
    }

    fun setInteractionState(hovered: List<String>, pressed: List<String>, focused: String?) {
        sendClientMessage(
            ClientMessage.SetInteractionState(
                hovered = hovered,
                pressed = pressed,
                focused = focused,
            ),
        )
    }

    // MARK: - Incoming Server Messages

    suspend fun handleServerMessage(message: ServerMessage) {
        when (message) {
            is ServerMessage.Snapshot -> {
                _state.update { current ->
                    current.copy(
                        snapshot = message.snapshot,
                        connectionState = RefinelConnectionState.Connected,
                        remotePreviewOverrides = RefinelPreviewOverlay(),
                        animationReplayTokens = emptyMap(),
                        lastError = null,
                    )
                }
            }

            is ServerMessage.Diff -> {
                val shouldClearOverrides = message.diff.nodePatches.isNotEmpty() ||
                    message.diff.tokensChanged ||
                    message.diff.fullTree != null
                _state.update { current ->
                    val updatedSnapshot = current.snapshot?.applyingDiff(message.diff)
                    val nextReplayTokens = if (message.diff.animations.isEmpty()) {
                        current.animationReplayTokens
                    } else {
                        current.animationReplayTokens.toMutableMap().apply {
                            for (nodeId in message.diff.animations) {
                                this[nodeId] = (this[nodeId] ?: 0) + 1
                            }
                        }
                    }
                    current.copy(
                        snapshot = updatedSnapshot,
                        remotePreviewOverrides = if (shouldClearOverrides) {
                            RefinelPreviewOverlay()
                        } else {
                            current.remotePreviewOverrides
                        },
                        animationReplayTokens = nextReplayTokens,
                    )
                }
            }

            is ServerMessage.PreviewPatch -> {
                _state.update {
                    it.copy(remotePreviewOverrides = message.toOverlay())
                }
            }

            ServerMessage.ClearPreview -> {
                _state.update {
                    it.copy(remotePreviewOverrides = RefinelPreviewOverlay())
                }
            }

            is ServerMessage.CapabilityRequest -> {
                executeCapabilityRequest(
                    requestId = message.requestId,
                    capability = message.capability,
                    args = message.args,
                )
            }

            is ServerMessage.Error -> {
                _state.update { it.copy(lastError = message.message) }
            }

            is ServerMessage.Variants,
            is ServerMessage.SelectionSync,
            is ServerMessage.DragLockState,
            is ServerMessage.EditAck -> Unit
        }
    }

    private suspend fun executeCapabilityRequest(
        requestId: String,
        capability: String,
        args: List<RuntimeValue>,
    ) {
        runCatching {
            capabilityExecutor.execute(capability, args)
        }.onSuccess { result ->
            sendClientMessage(
                ClientMessage.CapabilityResult(
                    requestId = requestId,
                    ok = true,
                    value = result,
                    error = null,
                )
            )
        }.onFailure { err ->
            sendClientMessage(
                ClientMessage.CapabilityResult(
                    requestId = requestId,
                    ok = false,
                    value = null,
                    error = err.message ?: "capability failed",
                )
            )
            _state.update { it.copy(lastError = err.message) }
        }
    }

    private fun sendClientMessage(message: ClientMessage) {
        outgoingMessageHandler?.let { handler ->
            handler(message)
            return
        }
        val socket = activeSocket ?: return
        runCatching {
            val encoded = RefinelJson.encodeToString<ClientMessage>(message)
            socket.send(encoded)
        }.onFailure { err ->
            _state.update { it.copy(lastError = err.message) }
        }
    }

    companion object {
        fun defaultOkHttpClient(): OkHttpClient = OkHttpClient.Builder()
            .pingInterval(20, TimeUnit.SECONDS)
            .connectTimeout(10, TimeUnit.SECONDS)
            .readTimeout(0, TimeUnit.MILLISECONDS)
            .build()
    }
}
