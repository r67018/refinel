package dev.refinel.sample.counter

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import dev.refinel.devkit.RefinelDevRoot

/**
 * Thin Android developer runtime app embedding [RefinelDevRoot].
 * Pass `--es ws_url ws://<lan-ip>:4190/ws` via `adb shell am start` to target a host machine,
 * or run `adb reverse tcp:4190 tcp:4190` and use the default emulator host loopback.
 */
class CounterDevActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        val wsUrl = intent?.getStringExtra(EXTRA_WS_URL)?.takeIf { it.isNotBlank() }
            ?: DEFAULT_WS_URL
        setContent {
            RefinelDevRoot(wsUrl = wsUrl)
        }
    }

    companion object {
        const val EXTRA_WS_URL: String = "ws_url"
        const val DEFAULT_WS_URL: String = "ws://10.0.2.2:4190/ws"
    }
}
