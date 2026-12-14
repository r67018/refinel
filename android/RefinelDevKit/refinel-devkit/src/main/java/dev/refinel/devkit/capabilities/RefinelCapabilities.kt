package dev.refinel.devkit.capabilities

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.os.Build
import android.os.VibrationEffect
import android.os.Vibrator
import android.os.VibratorManager
import dev.refinel.devkit.protocol.RuntimeValue
import java.util.Collections

sealed class RefinelCapabilityException(message: String) : Exception(message) {
    class UnsupportedCapability(val capability: String) :
        RefinelCapabilityException("Unsupported capability: $capability")

    class InvalidArguments(detail: String) :
        RefinelCapabilityException("Invalid capability arguments: $detail")
}

interface RefinelCapabilityExecutor {
    fun supports(capability: String): Boolean
    suspend fun execute(capability: String, args: List<RuntimeValue>): RuntimeValue
}

/** Real Android OS clipboard binding via `ClipboardManager` and `ClipData.newPlainText`. */
class AndroidClipboardCapability(
    private val context: Context,
) : RefinelCapabilityExecutor {
    override fun supports(capability: String): Boolean = capability == "clipboard/copy"

    override suspend fun execute(capability: String, args: List<RuntimeValue>): RuntimeValue {
        if (capability != "clipboard/copy") {
            throw RefinelCapabilityException.UnsupportedCapability(capability)
        }
        val text = args.firstOrNull()?.stringValue
            ?: throw RefinelCapabilityException.InvalidArguments("clipboard/copy expects 1 string argument")
        val manager = context.applicationContext.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
        manager?.setPrimaryClip(ClipData.newPlainText("refinel", text))
        return RuntimeValue.UnitVal
    }
}

/** Real Android OS haptics binding via `Vibrator` / `VibratorManager`. */
class AndroidHapticsCapability(
    private val context: Context,
) : RefinelCapabilityExecutor {
    override fun supports(capability: String): Boolean = capability == "haptics/impact"

    @Suppress("DEPRECATION")
    override suspend fun execute(capability: String, args: List<RuntimeValue>): RuntimeValue {
        if (capability != "haptics/impact") {
            throw RefinelCapabilityException.UnsupportedCapability(capability)
        }
        val style = args.firstOrNull()?.stringValue ?: "medium"
        val durationMs = when (style) {
            "light" -> 10L
            "heavy" -> 35L
            else -> 20L
        }
        val vibrator = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            val manager = context.applicationContext.getSystemService(Context.VIBRATOR_MANAGER_SERVICE) as? VibratorManager
            manager?.defaultVibrator
        } else {
            context.applicationContext.getSystemService(Context.VIBRATOR_SERVICE) as? Vibrator
        }
        vibrator?.vibrate(VibrationEffect.createOneShot(durationMs, VibrationEffect.DEFAULT_AMPLITUDE))
        return RuntimeValue.UnitVal
    }
}

/** In-memory mock clipboard capability for isolated dev/test runs without touching the OS clipboard. */
class MockClipboardCapability : RefinelCapabilityExecutor {
    private val mutableCopiedTexts: MutableList<String> = Collections.synchronizedList(mutableListOf())

    val copiedTexts: List<String>
        get() = synchronized(mutableCopiedTexts) { mutableCopiedTexts.toList() }

    val lastCopiedText: String?
        get() = synchronized(mutableCopiedTexts) { mutableCopiedTexts.lastOrNull() }

    fun reset() {
        synchronized(mutableCopiedTexts) { mutableCopiedTexts.clear() }
    }

    override fun supports(capability: String): Boolean = capability == "clipboard/copy"

    override suspend fun execute(capability: String, args: List<RuntimeValue>): RuntimeValue {
        if (capability != "clipboard/copy") {
            throw RefinelCapabilityException.UnsupportedCapability(capability)
        }
        val text = args.firstOrNull()?.stringValue
            ?: throw RefinelCapabilityException.InvalidArguments("clipboard/copy expects 1 string argument")
        synchronized(mutableCopiedTexts) { mutableCopiedTexts.add(text) }
        return RuntimeValue.UnitVal
    }
}

/** Composite executor dispatching to registered capability implementations in order. */
class CompositeCapabilityExecutor(
    private val executors: List<RefinelCapabilityExecutor>,
) : RefinelCapabilityExecutor {
    override fun supports(capability: String): Boolean =
        executors.any { it.supports(capability) }

    override suspend fun execute(capability: String, args: List<RuntimeValue>): RuntimeValue {
        val executor = executors.firstOrNull { it.supports(capability) }
            ?: throw RefinelCapabilityException.UnsupportedCapability(capability)
        return executor.execute(capability, args)
    }
}
