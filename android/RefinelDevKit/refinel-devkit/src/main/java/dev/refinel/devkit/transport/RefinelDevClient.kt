package dev.refinel.devkit.transport

import dev.refinel.devkit.capabilities.RefinelCapabilityExecutor
import dev.refinel.devkit.capabilities.MockClipboardCapability
import dev.refinel.devkit.protocol.ClientMessage
import dev.refinel.devkit.protocol.RefinelColorPair
import dev.refinel.devkit.protocol.RefinelJson
import dev.refinel.devkit.protocol.RefinelPreviewOverlay
import dev.refinel.devkit.protocol.RenderNode
import dev.refinel.devkit.protocol.ResolvedProp
import dev.refinel.devkit.protocol.ResolvedPropValue
import dev.refinel.devkit.protocol.RewriteOp
import dev.refinel.devkit.protocol.RuntimeSnapshot
import dev.refinel.devkit.protocol.RuntimeValue
import dev.refinel.devkit.protocol.ServerMessage
import dev.refinel.devkit.protocol.TokenCategory
import dev.refinel.devkit.protocol.VariantSnapshot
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

enum class RefinelColorSchemePreference(val label: String) {
    System("Auto"),
    Light("Light"),
    Dark("Dark");

    fun next(): RefinelColorSchemePreference = when (this) {
        System -> Light
        Light -> Dark
        Dark -> System
    }
}

/** Immutable reactive state snapshot observed by Jetpack Compose UI at 60fps. */
data class RefinelUiState(
    val snapshot: RuntimeSnapshot? = null,
    val sourceCode: String = "",
    val connectionState: RefinelConnectionState = RefinelConnectionState.Disconnected,
    val canUndo: Boolean = false,
    val canRedo: Boolean = false,
    val variantsActive: Boolean = false,
    val variants: List<VariantSnapshot> = emptyList(),
    val isEditMode: Boolean = false,
    val colorSchemeOverride: RefinelColorSchemePreference = RefinelColorSchemePreference.System,
    val mockCapabilitiesEnabled: Boolean = false,
    val selectedNodeId: String? = null,
    val selectedProperty: String? = null,
    val aiRequestNote: String = "",
    val lastToast: String? = null,
    val lastError: String? = null,
    val liveNodeOverrides: Map<String, Map<String, ResolvedPropValue>> = emptyMap(),
    val liveColorTokenOverrides: Map<String, RefinelColorPair> = emptyMap(),
    val liveNumberTokenOverrides: Map<String, Double> = emptyMap(),
    val remotePreviewOverrides: RefinelPreviewOverlay = RefinelPreviewOverlay(),
    val isLocalDragLocked: Boolean = false,
    val isRemoteDragLocked: Boolean = false,
) {
    val isDragLocked: Boolean
        get() = isLocalDragLocked || isRemoteDragLocked

    val isComparingVariants: Boolean
        get() = variantsActive && variants.isNotEmpty()

    val selectedNode: RenderNode?
        get() = selectedNodeId?.let { id -> snapshot?.tree?.findNode(id) }

    val currentLocalPreviewOverlay: RefinelPreviewOverlay
        get() = RefinelPreviewOverlay(
            nodeOverrides = liveNodeOverrides,
            colorTokenOverrides = liveColorTokenOverrides,
            numberTokenOverrides = liveNumberTokenOverrides,
        )

    private fun remoteColorTokenOverride(name: String): RefinelColorPair? =
        remotePreviewOverrides.colorTokenOverrides[name]
            ?: remotePreviewOverrides.colorTokenOverrides[":color/$name"]
            ?: remotePreviewOverrides.colorTokenOverrides["color/$name"]

    private fun remoteNumberTokenOverride(category: TokenCategory, name: String): Double? {
        val key = "${category.wireValue}/$name"
        return remotePreviewOverrides.numberTokenOverrides[key]
            ?: remotePreviewOverrides.numberTokenOverrides[":$key"]
    }

    fun effectiveColorToken(name: String): RefinelColorPair? {
        liveColorTokenOverrides[name]?.let { return it }
        remoteColorTokenOverride(name)?.let { return it }
        return snapshot?.tokens?.color(name)?.let { RefinelColorPair(it.light, it.dark) }
    }

    fun effectiveNumberToken(category: TokenCategory, name: String): Double? {
        val key = "${category.wireValue}/$name"
        liveNumberTokenOverrides[key]?.let { return it }
        remoteNumberTokenOverride(category, name)?.let { return it }
        return when (category) {
            TokenCategory.Space -> snapshot?.tokens?.space(name)?.value
            TokenCategory.Radius -> snapshot?.tokens?.radius(name)?.value
            TokenCategory.Color -> null
        }
    }

    /** Resolves a node property merging 60fps local + remote overrides without mutating runtime state. */
    fun effectiveValue(nodeId: String, prop: ResolvedProp): ResolvedPropValue {
        liveNodeOverrides[nodeId]?.get(prop.name)?.let { return it }
        remotePreviewOverrides.nodeOverrides[nodeId]?.get(prop.name)?.let { return it }
        val prov = prop.provenance
        if (prov is dev.refinel.devkit.protocol.PropProvenance.Token) {
            when (prov.category) {
                "color" -> {
                    val pair = liveColorTokenOverrides[prov.tokenName]
                        ?: remoteColorTokenOverride(prov.tokenName)
                    if (pair != null) {
                        return ResolvedPropValue.Color(light = pair.light, dark = pair.dark)
                    }
                }
                "space" -> {
                    val v = liveNumberTokenOverrides["space/${prov.tokenName}"]
                        ?: remoteNumberTokenOverride(TokenCategory.Space, prov.tokenName)
                    if (v != null) return ResolvedPropValue.Number(v)
                }
                "radius" -> {
                    val v = liveNumberTokenOverrides["radius/${prov.tokenName}"]
                        ?: remoteNumberTokenOverride(TokenCategory.Radius, prov.tokenName)
                    if (v != null) return ResolvedPropValue.Number(v)
                }
            }
        }
        return prop.value
    }

    /** Returns effective prop map for a render node with 60fps local + remote preview overlays. */
    fun effectiveProps(node: RenderNode): Map<String, ResolvedPropValue> {
        val out = LinkedHashMap<String, ResolvedPropValue>()
        for (prop in node.props) {
            out[prop.name] = effectiveValue(node.id, prop)
        }
        remotePreviewOverrides.nodeOverrides[node.id]?.forEach { (name, value) ->
            if (liveNodeOverrides[node.id]?.containsKey(name) != true) {
                out[name] = value
            }
        }
        liveNodeOverrides[node.id]?.forEach { (name, value) ->
            out[name] = value
        }
        return out
    }
}

/**
 * WebSocket transport and 60fps live state controller for the Android Jetpack Compose Refinel runtime.
 * Connects to `refinel-server` (`ws://<host>:4190/ws`) with auto-reconnect, live `PreviewPatch` relay,
 * `SelectionSync` with PC GPUI Studio, `SetDragLock`, `Undo`/`Redo`, and Comparison Mode.
 */
class RefinelDevClient(
    val wsUrl: String = "ws://10.0.2.2:4190/ws",
    val realCapabilityExecutor: RefinelCapabilityExecutor = MockClipboardCapability(),
    val mockClipboard: MockClipboardCapability = MockClipboardCapability(),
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
    private var toastJob: Job? = null
    private var previewBroadcastJob: Job? = null
    private var lastPreviewBroadcastMs: Long = 0L
    private val debouncedCommitJobs = mutableMapOf<String, Job>()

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
        toastJob?.cancel()
        toastJob = null
        previewBroadcastJob?.cancel()
        previewBroadcastJob = null
        debouncedCommitJobs.values.forEach { it.cancel() }
        debouncedCommitJobs.clear()
        activeSocket?.close(1000, "client disconnected")
        activeSocket = null
        _state.update {
            it.copy(
                connectionState = RefinelConnectionState.Disconnected,
                isLocalDragLocked = false,
                isRemoteDragLocked = false,
            )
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
                if (_state.value.mockCapabilitiesEnabled) {
                    sendClientMessage(ClientMessage.SetMockMode(enabled = true))
                }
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

    // MARK: - Outgoing Actions & Edits

    fun invokeAction(action: String, args: List<RuntimeValue> = emptyList()) {
        sendClientMessage(ClientMessage.InvokeAction(action = action, args = args))
    }

    fun setState(name: String, value: RuntimeValue) {
        sendClientMessage(ClientMessage.SetState(name = name, value = value))
    }

    fun undo() {
        if (!_state.value.canUndo) return
        cancelPendingDebouncedCommits()
        cancelPendingPreviewBroadcast()
        setDragLock(false)
        sendClientMessage(ClientMessage.Undo)
    }

    fun redo() {
        if (!_state.value.canRedo) return
        cancelPendingDebouncedCommits()
        cancelPendingPreviewBroadcast()
        setDragLock(false)
        sendClientMessage(ClientMessage.Redo)
    }

    fun invokeVariantAction(variantId: String, action: String, args: List<RuntimeValue> = emptyList()) {
        sendClientMessage(ClientMessage.InvokeVariantAction(variantId = variantId, action = action, args = args))
    }

    fun setVariantState(variantId: String, name: String, value: RuntimeValue) {
        sendClientMessage(ClientMessage.SetVariantState(variantId = variantId, name = name, value = value))
    }

    fun adoptVariant(variantId: String) {
        sendClientMessage(ClientMessage.AdoptVariant(variantId = variantId))
    }

    fun dismissVariants() {
        sendClientMessage(ClientMessage.DismissVariants)
    }

    fun setEditMode(enabled: Boolean) {
        _state.update { it.copy(isEditMode = enabled) }
    }

    fun toggleEditMode() {
        _state.update { it.copy(isEditMode = !it.isEditMode) }
    }

    fun cycleColorScheme() {
        _state.update { it.copy(colorSchemeOverride = it.colorSchemeOverride.next()) }
    }

    fun setMockCapabilitiesEnabled(enabled: Boolean) {
        if (_state.value.mockCapabilitiesEnabled == enabled) return
        _state.update { it.copy(mockCapabilitiesEnabled = enabled) }
        sendClientMessage(ClientMessage.SetMockMode(enabled = enabled))
    }

    fun selectNode(nodeId: String?, property: String? = null, aiRequest: String? = null) {
        _state.update {
            it.copy(
                selectedNodeId = nodeId,
                selectedProperty = property,
                aiRequestNote = aiRequest ?: if (nodeId == null) "" else it.aiRequestNote,
            )
        }
        sendClientMessage(ClientMessage.SelectNode(nodeId = nodeId, property = property, aiRequest = aiRequest))
    }

    fun sendAiRequest(nodeId: String, property: String?, note: String) {
        val trimmed = note.trim()
        if (trimmed.isEmpty()) return
        _state.update {
            it.copy(
                selectedNodeId = nodeId,
                selectedProperty = property,
                aiRequestNote = trimmed,
            )
        }
        sendClientMessage(ClientMessage.SelectNode(nodeId = nodeId, property = property, aiRequest = trimmed))
        showToast("AIへ依頼を送信しました")
    }

    fun commitEdit(ops: List<RewriteOp>) {
        if (ops.isEmpty()) return
        cancelPendingPreviewBroadcast()
        sendClientMessage(ClientMessage.CommitEdit(ops = ops))
    }

    fun toggleStackAxis(nodeId: String) {
        commitEdit(listOf(RewriteOp.ToggleStackAxis(nodeId = nodeId)))
    }

    fun moveNode(nodeId: String, targetParentId: String, index: Int) {
        commitEdit(listOf(RewriteOp.MoveNode(nodeId = nodeId, targetParentId = targetParentId, index = index)))
    }

    fun setDragLock(active: Boolean) {
        if (_state.value.isLocalDragLocked == active) return
        _state.update { it.copy(isLocalDragLocked = active) }
        if (!active) {
            cancelPendingPreviewBroadcast()
        }
        sendClientMessage(ClientMessage.SetDragLock(active = active))
    }

    fun broadcastPreviewPatchNow() {
        cancelPendingPreviewBroadcast()
        lastPreviewBroadcastMs = System.currentTimeMillis()
        sendClientMessage(ClientMessage.PreviewPatch.fromOverlay(_state.value.currentLocalPreviewOverlay))
    }

    fun scheduleThrottledPreviewPatch(intervalMs: Long = 16L) {
        val now = System.currentTimeMillis()
        val elapsed = now - lastPreviewBroadcastMs
        if (elapsed >= intervalMs && previewBroadcastJob == null) {
            lastPreviewBroadcastMs = now
            sendClientMessage(ClientMessage.PreviewPatch.fromOverlay(_state.value.currentLocalPreviewOverlay))
            return
        }
        if (previewBroadcastJob != null) return
        val remaining = (intervalMs - elapsed).coerceAtLeast(1L)
        previewBroadcastJob = scope.launch {
            delay(remaining)
            previewBroadcastJob = null
            val overlay = _state.value.currentLocalPreviewOverlay
            if (!overlay.isEmpty) {
                lastPreviewBroadcastMs = System.currentTimeMillis()
                sendClientMessage(ClientMessage.PreviewPatch.fromOverlay(overlay))
            }
        }
    }

    fun clearPreviewBroadcast() {
        cancelPendingPreviewBroadcast()
        sendClientMessage(ClientMessage.ClearPreview)
    }

    fun cancelPendingPreviewBroadcast() {
        previewBroadcastJob?.cancel()
        previewBroadcastJob = null
    }

    fun scheduleDebouncedCommit(
        key: String,
        delayMs: Long = 320L,
        releaseDragLockAfterCommit: Boolean = false,
        ops: List<RewriteOp>,
    ) {
        debouncedCommitJobs[key]?.cancel()
        debouncedCommitJobs[key] = scope.launch {
            delay(delayMs)
            debouncedCommitJobs.remove(key)
            commitEdit(ops)
            if (releaseDragLockAfterCommit) {
                setDragLock(false)
            }
        }
    }

    fun cancelPendingDebouncedCommits() {
        debouncedCommitJobs.values.forEach { it.cancel() }
        debouncedCommitJobs.clear()
    }

    // MARK: - 60fps Live Override Helpers

    fun setLiveNodePropOverride(
        nodeId: String,
        prop: String,
        value: ResolvedPropValue,
        broadcast: Boolean = false,
    ) {
        _state.update { current ->
            val updatedNodes = current.liveNodeOverrides.toMutableMap()
            val updatedProps = (updatedNodes[nodeId] ?: emptyMap()).toMutableMap()
            updatedProps[prop] = value
            updatedNodes[nodeId] = updatedProps
            current.copy(liveNodeOverrides = updatedNodes)
        }
        if (broadcast) {
            scheduleThrottledPreviewPatch()
        }
    }

    fun setLiveColorTokenOverride(
        name: String,
        light: String,
        dark: String,
        broadcast: Boolean = false,
    ) {
        _state.update { current ->
            val updated = current.liveColorTokenOverrides.toMutableMap()
            updated[name] = RefinelColorPair(light = light, dark = dark)
            current.copy(liveColorTokenOverrides = updated)
        }
        if (broadcast) {
            scheduleThrottledPreviewPatch()
        }
    }

    fun setLiveNumberTokenOverride(
        category: TokenCategory,
        name: String,
        value: Double,
        broadcast: Boolean = false,
    ) {
        val key = "${category.wireValue}/$name"
        _state.update { current ->
            val updated = current.liveNumberTokenOverrides.toMutableMap()
            updated[key] = value
            current.copy(liveNumberTokenOverrides = updated)
        }
        if (broadcast) {
            scheduleThrottledPreviewPatch()
        }
    }

    fun clearAllLiveOverrides() {
        cancelPendingPreviewBroadcast()
        _state.update {
            it.copy(
                liveNodeOverrides = emptyMap(),
                liveColorTokenOverrides = emptyMap(),
                liveNumberTokenOverrides = emptyMap(),
                remotePreviewOverrides = RefinelPreviewOverlay(),
            )
        }
    }

    // MARK: - Incoming Server Messages

    suspend fun handleServerMessage(message: ServerMessage) {
        when (message) {
            is ServerMessage.Snapshot -> {
                cancelPendingPreviewBroadcast()
                _state.update { current ->
                    val keepSelection = current.selectedNodeId?.let { id ->
                        message.snapshot.tree.findNode(id) != null
                    } ?: false
                    current.copy(
                        snapshot = message.snapshot,
                        sourceCode = message.source,
                        canUndo = message.canUndo,
                        canRedo = message.canRedo,
                        connectionState = RefinelConnectionState.Connected,
                        liveNodeOverrides = emptyMap(),
                        liveColorTokenOverrides = emptyMap(),
                        liveNumberTokenOverrides = emptyMap(),
                        remotePreviewOverrides = RefinelPreviewOverlay(),
                        selectedNodeId = if (keepSelection) current.selectedNodeId else null,
                        selectedProperty = if (keepSelection) current.selectedProperty else null,
                    )
                }
            }

            is ServerMessage.Diff -> {
                val shouldClearOverrides = message.diff.nodePatches.isNotEmpty() ||
                    message.diff.tokensChanged ||
                    message.diff.fullTree != null
                if (shouldClearOverrides) {
                    cancelPendingPreviewBroadcast()
                }
                _state.update { current ->
                    val updatedSnapshot = current.snapshot?.applyingDiff(message.diff)
                    val keepSelection = if (updatedSnapshot != null && current.selectedNodeId != null) {
                        updatedSnapshot.tree.findNode(current.selectedNodeId) != null
                    } else {
                        true
                    }
                    current.copy(
                        snapshot = updatedSnapshot,
                        canUndo = message.canUndo,
                        canRedo = message.canRedo,
                        selectedNodeId = if (keepSelection) current.selectedNodeId else null,
                        selectedProperty = if (keepSelection) current.selectedProperty else null,
                        liveNodeOverrides = if (shouldClearOverrides) emptyMap() else current.liveNodeOverrides,
                        liveColorTokenOverrides = if (shouldClearOverrides) emptyMap() else current.liveColorTokenOverrides,
                        liveNumberTokenOverrides = if (shouldClearOverrides) emptyMap() else current.liveNumberTokenOverrides,
                        remotePreviewOverrides = if (shouldClearOverrides) RefinelPreviewOverlay() else current.remotePreviewOverrides,
                    )
                }
            }

            is ServerMessage.Variants -> {
                _state.update {
                    it.copy(
                        variantsActive = message.active && message.variants.isNotEmpty(),
                        variants = if (message.active) message.variants else emptyList(),
                        canUndo = message.canUndo,
                        canRedo = message.canRedo,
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

            is ServerMessage.SelectionSync -> {
                val sel = message.selection
                _state.update { current ->
                    if (sel == null) {
                        current.copy(
                            selectedNodeId = null,
                            selectedProperty = null,
                            aiRequestNote = "",
                        )
                    } else if (current.snapshot == null || current.snapshot.tree.findNode(sel.nodeId) != null) {
                        current.copy(
                            selectedNodeId = sel.nodeId,
                            selectedProperty = sel.property,
                            aiRequestNote = sel.aiRequest ?: current.aiRequestNote,
                        )
                    } else {
                        current
                    }
                }
            }

            is ServerMessage.DragLockState -> {
                _state.update { it.copy(isRemoteDragLocked = message.active) }
            }

            is ServerMessage.CapabilityRequest -> {
                executeCapabilityRequest(
                    requestId = message.requestId,
                    capability = message.capability,
                    args = message.args,
                )
            }

            is ServerMessage.EditAck -> {
                clearAllLiveOverrides()
                if (message.ok) {
                    _state.update { it.copy(lastError = null) }
                    showToast("保存しました")
                } else {
                    val errorMsg = message.error ?: "更新に失敗しました"
                    _state.update { it.copy(lastError = errorMsg) }
                    showToast(errorMsg)
                }
            }

            is ServerMessage.Error -> {
                _state.update { it.copy(lastError = message.message) }
                showToast(message.message)
            }
        }
    }

    private suspend fun executeCapabilityRequest(
        requestId: String,
        capability: String,
        args: List<RuntimeValue>,
    ) {
        val executor = if (_state.value.mockCapabilitiesEnabled) mockClipboard else realCapabilityExecutor
        runCatching {
            executor.execute(capability, args)
        }.onSuccess { result ->
            sendClientMessage(
                ClientMessage.CapabilityResult(
                    requestId = requestId,
                    ok = true,
                    value = result,
                    error = null,
                )
            )
            if (capability == "clipboard/copy") {
                args.firstOrNull()?.stringValue?.let { copied ->
                    showToast("コピー: $copied")
                }
            }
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

    fun showToast(message: String) {
        _state.update { it.copy(lastToast = message) }
        toastJob?.cancel()
        toastJob = scope.launch {
            delay(2800L)
            _state.update { if (it.lastToast == message) it.copy(lastToast = null) else it }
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
