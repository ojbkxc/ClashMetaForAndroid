package com.github.kr328.clash.core

import com.github.kr328.clash.core.bridge.GoRankingHistoryReceipt
import kotlinx.serialization.json.*

/** Raw source identities stay inside the core memory only. Never persist or
 * expose this DTO, including its diagnostic representation. */
internal data class GoHistoryKey(val dimension: GoTrafficDeltaWindow.Dimension, val name: String, val uid: Int?) {
    override fun toString() = "GoHistoryKey(<redacted>)"
}
internal data class GoHistoryCounts(val up: Long, val down: Long)
internal class GoHistorySample(
    val serial: Long, val sequence: Long, val startedAt: Long, val sampledAt: Long,
    val complete: Boolean, val rows: Map<GoHistoryKey, GoHistoryCounts>,
) {
    override fun toString() = "GoHistorySample(<redacted>)"
}
internal class GoRankingCombined(val display: JsonObject, val history: GoHistorySample?) {
    override fun toString() = "GoRankingCombined(<redacted>)"
}

internal object GoTrafficHistoryParser {
    const val MAX_ROWS = 128 + 2048 + 512 + 3
    const val MAX_WALL = 253402300799999L
    private val NUMBER = Regex("0|[1-9][0-9]*")
    private val PACKAGE = Regex("[A-Za-z][A-Za-z0-9_]*(?:\\.[A-Za-z][A-Za-z0-9_]*)*")
    private val DOMAIN = Regex("[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?")
    private fun JsonObject.string(k: String): String =
        (get(k) as? JsonPrimitive)?.takeIf { it.isString }?.content ?: error("invalid history source")
    private fun scalar(raw: String): Long =
        raw.takeIf(NUMBER::matches)?.toLongOrNull() ?: error("invalid history number")
    private fun JsonObject.number(k: String): Long =
        scalar((get(k) as? JsonPrimitive)?.takeUnless { it.isString }?.content ?: error("invalid history number"))
    private fun JsonObject.bool(k: String): Boolean =
        (get(k) as? JsonPrimitive)?.takeUnless { it.isString }?.booleanOrNull ?: error("invalid history flag")
    private fun bounded(s: String): Boolean = s.length <= 128 && s.toByteArray(Charsets.UTF_8).size <= 512 &&
        s.none { it.isISOControl() || Character.getType(it) == Character.FORMAT.toInt() || it == '\ufffd' }

    fun combined(raw: String, checkpoint: () -> Unit): GoRankingCombined? {
        require(raw.length <= GoRankingHistoryReceipt.MAX_BYTES &&
            raw.toByteArray(Charsets.UTF_8).size <= GoRankingHistoryReceipt.MAX_BYTES)
        checkpoint()
        val root = Json.parseToJsonElement(raw) as? JsonObject ?: return null
        if (root.keys != setOf("scope", "display", "history") ||
            root.string("scope") != "session-history-and-display-v1") return null
        val display = root["display"] as? JsonObject ?: return null
        if (display.string("scope") != "session") return null
        // History can be absent independently of a valid ordinary display.
        val history = (root["history"] as? JsonObject)?.let { document ->
            try { parse(document, checkpoint) }
            catch (cancelled: java.util.concurrent.CancellationException) { throw cancelled }
            catch (_: Exception) { null }
        }
        return GoRankingCombined(display, history)
    }

    private fun parse(root: JsonObject, checkpoint: () -> Unit): GoHistorySample {
        require(root.keys == setOf("scope", "serial", "sequence", "startedAtEpochMs", "sampledAtEpochMs", "complete", "entries") &&
            root.string("scope") == "session-history-v1")
        val serial = scalar(root.string("serial")).also { require(it > 0) }
        val sequence = scalar(root.string("sequence")).also { require(it > 0) }
        val started = root.number("startedAtEpochMs").also { require(it in 0..MAX_WALL) }
        val sampled = root.number("sampledAtEpochMs").also { require(it in started..MAX_WALL) }
        val complete = root.bool("complete")
        val entries = root["entries"] as? JsonArray ?: error("invalid history rows")
        require(entries.size <= MAX_ROWS)
        val rows = LinkedHashMap<GoHistoryKey, GoHistoryCounts>()
        val sums = Array(3) { GoHistoryCounts(0, 0) }
        for (item in entries) {
            checkpoint()
            val row = item as? JsonObject ?: error("invalid history row")
            require(row.keys == setOf("dimension", "name", "upload", "download") ||
                row.keys == setOf("dimension", "name", "upload", "download", "uid"))
            val dimension = when (row.string("dimension")) {
                "app" -> GoTrafficDeltaWindow.Dimension.APPLICATION
                "site" -> GoTrafficDeltaWindow.Dimension.WEBSITE
                "node" -> GoTrafficDeltaWindow.Dimension.NODE
                else -> error("invalid history dimension")
            }
            val name = row.string("name").also { require(bounded(it)) }
            val uid = if ("uid" in row) row.number("uid").also { require(it in 1..Int.MAX_VALUE.toLong()) }.toInt() else null
            require(dimension == GoTrafficDeltaWindow.Dimension.APPLICATION || uid == null)
            if (dimension == GoTrafficDeltaWindow.Dimension.APPLICATION) require(
                (name.isEmpty() && uid == null) || PACKAGE.matches(name)
            )
            if (dimension == GoTrafficDeltaWindow.Dimension.WEBSITE && name.isNotEmpty()) require(
                name.contains('.') && name.substringAfterLast('.').any { it in 'a'..'z' } &&
                    name.split('.').all(DOMAIN::matches)
            )
            val counts = GoHistoryCounts(row.number("upload"), row.number("download"))
            require(counts.up > 0 || counts.down > 0)
            require(rows.put(GoHistoryKey(dimension, name, uid), counts) == null)
            sums[dimension.ordinal] = add(sums[dimension.ordinal], counts)
        }
        require(sums.all { it == sums[0] })
        return GoHistorySample(serial, sequence, started, sampled, complete, rows)
    }

    fun add(a: GoHistoryCounts, b: GoHistoryCounts): GoHistoryCounts {
        require(a.up >= 0 && a.down >= 0 && b.up >= 0 && b.down >= 0 &&
            a.up <= Long.MAX_VALUE - b.up && a.down <= Long.MAX_VALUE - b.down)
        return GoHistoryCounts(a.up + b.up, a.down + b.down)
    }
}
