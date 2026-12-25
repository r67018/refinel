import androidx.compose.foundation.Canvas
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.foundation.layout.size
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Fill
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.scale

data class RefinelIconShape(val pathData: String, val filled: Boolean = false)

private class RefinelPathCursor(val data: String) {
    var pos = 0
    fun skipWs() { while (pos < data.length && (data[pos] == ' ' || data[pos] == ',' || data[pos] == '\n' || data[pos] == '\t')) pos++ }
    fun nextCommand(): Char? { skipWs(); if (pos >= data.length) return null; val c = data[pos]; pos++; return c }
    fun readNumber(): Float {
        skipWs()
        val start = pos
        if (pos < data.length && (data[pos] == '-' || data[pos] == '+')) pos++
        var dot = false
        while (pos < data.length) {
            val ch = data[pos]
            if (ch.isDigit()) pos++ else if (ch == '.' && !dot) { dot = true; pos++ } else break
        }
        return data.substring(start, pos).toFloatOrNull() ?: 0f
    }
    fun hasNumber(): Boolean { skipWs(); return pos < data.length && (data[pos].isDigit() || data[pos] == '-' || data[pos] == '+' || data[pos] == '.') }
}

fun refinelLucidePath(data: String): Path {
    val path = Path()
    val cur = RefinelPathCursor(data)
    var cmd = cur.nextCommand()
    while (cmd != null) {
        when (cmd.uppercaseChar()) {
            'M' -> { path.moveTo(cur.readNumber(), cur.readNumber()); while (cur.hasNumber()) path.lineTo(cur.readNumber(), cur.readNumber()) }
            'L' -> { while (cur.hasNumber()) path.lineTo(cur.readNumber(), cur.readNumber()) }
            'C' -> { while (cur.hasNumber()) { val x1 = cur.readNumber(); val y1 = cur.readNumber(); val x2 = cur.readNumber(); val y2 = cur.readNumber(); val x = cur.readNumber(); val y = cur.readNumber(); path.cubicTo(x1, y1, x2, y2, x, y) } }
            'Z' -> path.close()
            else -> {}
        }
        cmd = cur.nextCommand()
    }
    return path
}

@Composable
fun RefinelVectorIcon(pathData: String, size: androidx.compose.ui.unit.Dp, color: Color, modifier: Modifier = Modifier, filled: Boolean = false) {
    val path = remember(pathData) { refinelLucidePath(pathData) }
    Canvas(modifier.then(Modifier.size(size))) {
        val factor = this.size.minDimension / 24f
        scale(factor, pivot = Offset.Zero) {
            if (filled) {
                drawPath(path, color, style = Fill)
            } else {
                drawPath(path, color, style = Stroke(width = 2f, cap = StrokeCap.Round, join = StrokeJoin.Round))
            }
        }
    }
}

@Composable
fun RefinelVectorIcon(shapes: List<RefinelIconShape>, size: androidx.compose.ui.unit.Dp, color: Color, modifier: Modifier = Modifier) {
    val parsed = remember(shapes) { shapes.map { refinelLucidePath(it.pathData) to it.filled } }
    Canvas(modifier.then(Modifier.size(size))) {
        val factor = this.size.minDimension / 24f
        scale(factor, pivot = Offset.Zero) {
            for ((path, filled) in parsed) {
                if (filled) {
                    drawPath(path, color, style = Fill)
                } else {
                    drawPath(path, color, style = Stroke(width = 2f, cap = StrokeCap.Round, join = StrokeJoin.Round))
                }
            }
        }
    }
}
