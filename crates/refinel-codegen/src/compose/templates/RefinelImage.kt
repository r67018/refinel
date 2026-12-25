import android.graphics.BitmapFactory
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/**
 * Refinel image renderer supporting local Android assets, drawable fallback, and remote HTTP(S) URLs.
 *
 * Asset & Network Contract:
 * 1. `http://` and `https://` sources are fetched asynchronously on `Dispatchers.IO` via
 *    `HttpURLConnection` and decoded with `BitmapFactory.decodeStream`.
 * 2. Local paths (e.g. `:asset/<name>` or `"assets/hero.png"`):
 *    - Primary: Android app assets at `src/main/assets/<relative-path>` via `context.assets.open(...)`.
 *    - Fallback: sanitized Android drawable resource (`File(src).nameWithoutExtension`, lowercased,
 *      non-`[a-z0-9_]` replaced with `_`).
 * 3. While loading or if missing, renders a neutral placeholder box carrying `alt` contentDescription.
 */
@Composable
fun RefinelImage(
    src: String,
    alt: String = "",
    contentScale: ContentScale = ContentScale.Crop,
    modifier: Modifier = Modifier,
) {
    val context = LocalContext.current
    var bitmap by remember(src) { mutableStateOf<ImageBitmap?>(null) }

    LaunchedEffect(src, context) {
        bitmap = withContext(Dispatchers.IO) {
            val trimmed = src.trim()
            if (trimmed.isEmpty()) {
                null
            } else {
                val lower = trimmed.lowercase()
                if (lower.startsWith("http://") || lower.startsWith("https://")) {
                    var connection: HttpURLConnection? = null
                    try {
                        connection = (URL(trimmed).openConnection() as? HttpURLConnection)?.apply {
                            connectTimeout = 15000
                            readTimeout = 15000
                            instanceFollowRedirects = true
                        }
                        connection?.inputStream?.use { stream ->
                            BitmapFactory.decodeStream(stream)?.asImageBitmap()
                        }
                    } catch (_: Exception) {
                        null
                    } finally {
                        connection?.disconnect()
                    }
                } else {
                    var cleanPath = trimmed
                    while (cleanPath.startsWith("./") || cleanPath.startsWith("/")) {
                        cleanPath = cleanPath.removePrefix("./").removePrefix("/")
                    }
                    val fromAssets = if (cleanPath.isNotEmpty()) {
                        try {
                            context.assets.open(cleanPath).use { stream ->
                                BitmapFactory.decodeStream(stream)?.asImageBitmap()
                            }
                        } catch (_: Exception) {
                            null
                        }
                    } else {
                        null
                    }
                    if (fromAssets != null) {
                        fromAssets
                    } else {
                        val resName = File(trimmed)
                            .nameWithoutExtension
                            .lowercase()
                            .replace(Regex("[^a-z0-9_]"), "_")
                        if (resName.isNotEmpty()) {
                            val resId = context.resources.getIdentifier(
                                resName,
                                "drawable",
                                context.packageName,
                            )
                            if (resId != 0) {
                                BitmapFactory.decodeResource(context.resources, resId)
                                    ?.asImageBitmap()
                            } else {
                                null
                            }
                        } else {
                            null
                        }
                    }
                }
            }
        }
    }

    val loaded = bitmap
    if (loaded != null) {
        Image(
            bitmap = loaded,
            contentDescription = alt.ifEmpty { null },
            contentScale = contentScale,
            modifier = modifier,
        )
    } else {
        Box(
            modifier = modifier
                .background(Color.Gray.copy(alpha = 0.12f))
                .semantics {
                    if (alt.isNotEmpty()) {
                        this.contentDescription = alt
                    }
                },
        )
    }
}
