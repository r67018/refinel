package dev.refinel.devkit.capabilities

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.VibrationEffect
import android.os.Vibrator
import android.os.VibratorManager
import dev.refinel.devkit.protocol.RuntimeValue
import java.util.Collections
import java.util.Locale
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap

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

/** Checks whether an external URL uses an allowed scheme (`http`, `https`, `mailto`, `tel`). */
fun isAllowedExternalUrl(raw: String): Boolean {
    val trimmed = raw.trim()
    val lower = trimmed.lowercase()
    return lower.startsWith("http://") ||
        lower.startsWith("https://") ||
        lower.startsWith("mailto:") ||
        lower.startsWith("tel:")
}

/** Real Android key-value storage binding via `SharedPreferences("refinel_storage")`. */
class AndroidStorageCapability(
    private val context: Context,
) : RefinelCapabilityExecutor {
    override fun supports(capability: String): Boolean =
        capability == "storage/get" || capability == "storage/set" || capability == "storage/remove"

    override suspend fun execute(capability: String, args: List<RuntimeValue>): RuntimeValue {
        val prefs = context.applicationContext.getSharedPreferences("refinel_storage", Context.MODE_PRIVATE)
        return when (capability) {
            "storage/get" -> {
                val key = args.firstOrNull()?.stringValue
                    ?: throw RefinelCapabilityException.InvalidArguments("storage/get expects 1 string argument")
                val value = prefs.getString(key, null)
                RuntimeValue.OptionVal(value?.let { RuntimeValue.StringVal(it) })
            }
            "storage/set" -> {
                val key = args.getOrNull(0)?.stringValue
                val value = args.getOrNull(1)?.stringValue
                if (key == null || value == null) {
                    throw RefinelCapabilityException.InvalidArguments("storage/set expects 2 string arguments")
                }
                prefs.edit().putString(key, value).apply()
                RuntimeValue.UnitVal
            }
            "storage/remove" -> {
                val key = args.firstOrNull()?.stringValue
                    ?: throw RefinelCapabilityException.InvalidArguments("storage/remove expects 1 string argument")
                prefs.edit().remove(key).apply()
                RuntimeValue.UnitVal
            }
            else -> throw RefinelCapabilityException.UnsupportedCapability(capability)
        }
    }
}

/** Real Android external URL opener via `Intent.ACTION_VIEW` with scheme validation. */
class AndroidUrlOpenCapability(
    private val context: Context,
) : RefinelCapabilityExecutor {
    override fun supports(capability: String): Boolean = capability == "url/open"

    override suspend fun execute(capability: String, args: List<RuntimeValue>): RuntimeValue {
        if (capability != "url/open") {
            throw RefinelCapabilityException.UnsupportedCapability(capability)
        }
        val rawUrl = args.firstOrNull()?.stringValue
            ?: throw RefinelCapabilityException.InvalidArguments("url/open expects 1 string argument")
        if (!isAllowedExternalUrl(rawUrl)) {
            return RuntimeValue.BoolVal(false)
        }
        val opened = runCatching {
            val intent = Intent(Intent.ACTION_VIEW, Uri.parse(rawUrl.trim())).apply {
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            }
            context.applicationContext.startActivity(intent)
            true
        }.getOrDefault(false)
        return RuntimeValue.BoolVal(opened)
    }
}

/** In-memory mock key-value storage capability for isolated unit tests. */
class MockStorageCapability : RefinelCapabilityExecutor {
    private val store = ConcurrentHashMap<String, String>()

    override fun supports(capability: String): Boolean =
        capability == "storage/get" || capability == "storage/set" || capability == "storage/remove"

    override suspend fun execute(capability: String, args: List<RuntimeValue>): RuntimeValue = when (capability) {
        "storage/get" -> {
            val key = args.firstOrNull()?.stringValue
                ?: throw RefinelCapabilityException.InvalidArguments("storage/get expects 1 string argument")
            RuntimeValue.OptionVal(store[key]?.let { RuntimeValue.StringVal(it) })
        }
        "storage/set" -> {
            val key = args.getOrNull(0)?.stringValue
            val value = args.getOrNull(1)?.stringValue
            if (key == null || value == null) {
                throw RefinelCapabilityException.InvalidArguments("storage/set expects 2 string arguments")
            }
            store[key] = value
            RuntimeValue.UnitVal
        }
        "storage/remove" -> {
            val key = args.firstOrNull()?.stringValue
                ?: throw RefinelCapabilityException.InvalidArguments("storage/remove expects 1 string argument")
            store.remove(key)
            RuntimeValue.UnitVal
        }
        else -> throw RefinelCapabilityException.UnsupportedCapability(capability)
    }
}

/** In-memory mock URL opener for isolated unit tests. */
class MockUrlOpenCapability : RefinelCapabilityExecutor {
    private val mutableOpenedUrls: MutableList<String> = Collections.synchronizedList(mutableListOf())

    val openedUrls: List<String>
        get() = synchronized(mutableOpenedUrls) { mutableOpenedUrls.toList() }

    override fun supports(capability: String): Boolean = capability == "url/open"

    override suspend fun execute(capability: String, args: List<RuntimeValue>): RuntimeValue {
        if (capability != "url/open") {
            throw RefinelCapabilityException.UnsupportedCapability(capability)
        }
        val rawUrl = args.firstOrNull()?.stringValue
            ?: throw RefinelCapabilityException.InvalidArguments("url/open expects 1 string argument")
        if (!isAllowedExternalUrl(rawUrl)) {
            return RuntimeValue.BoolVal(false)
        }
        synchronized(mutableOpenedUrls) { mutableOpenedUrls.add(rawUrl.trim()) }
        return RuntimeValue.BoolVal(true)
    }
}

/** Real Android RFC 4122 v4 UUID capability (`device/uuid`). */
class AndroidDeviceUuidCapability : RefinelCapabilityExecutor {
    override fun supports(capability: String): Boolean = capability == "device/uuid"

    override suspend fun execute(capability: String, args: List<RuntimeValue>): RuntimeValue {
        if (capability != "device/uuid") {
            throw RefinelCapabilityException.UnsupportedCapability(capability)
        }
        return RuntimeValue.StringVal(UUID.randomUUID().toString().lowercase(Locale.ROOT))
    }
}

/** Real Android Unix epoch millisecond clock capability (`clock/now-ms`). */
class AndroidClockCapability : RefinelCapabilityExecutor {
    override fun supports(capability: String): Boolean = capability == "clock/now-ms"

    override suspend fun execute(capability: String, args: List<RuntimeValue>): RuntimeValue {
        if (capability != "clock/now-ms") {
            throw RefinelCapabilityException.UnsupportedCapability(capability)
        }
        return RuntimeValue.FloatVal(System.currentTimeMillis().toDouble())
    }
}

/** Deterministic mock UUID capability for isolated unit tests. */
class MockDeviceUuidCapability(
    private val nextUuid: () -> String = { "00000000-0000-4000-8000-000000000001" },
) : RefinelCapabilityExecutor {
    override fun supports(capability: String): Boolean = capability == "device/uuid"

    override suspend fun execute(capability: String, args: List<RuntimeValue>): RuntimeValue {
        if (capability != "device/uuid") {
            throw RefinelCapabilityException.UnsupportedCapability(capability)
        }
        return RuntimeValue.StringVal(nextUuid().lowercase(Locale.ROOT))
    }
}

/** Deterministic mock clock capability for isolated unit tests. */
class MockClockCapability(
    private val nowMs: () -> Long = { 1_700_000_000_000L },
) : RefinelCapabilityExecutor {
    override fun supports(capability: String): Boolean = capability == "clock/now-ms"

    override suspend fun execute(capability: String, args: List<RuntimeValue>): RuntimeValue {
        if (capability != "clock/now-ms") {
            throw RefinelCapabilityException.UnsupportedCapability(capability)
        }
        return RuntimeValue.FloatVal(nowMs().toDouble())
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
