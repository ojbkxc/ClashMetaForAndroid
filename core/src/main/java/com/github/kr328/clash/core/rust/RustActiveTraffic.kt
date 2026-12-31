package com.github.kr328.clash.core.rust

import com.github.kr328.clash.core.model.ActiveTrafficRanking
import com.github.kr328.clash.core.model.ActiveTrafficRankRow
import kotlinx.serialization.json.*
import java.net.IDN
import java.util.Locale

/** Pinned Meow /connections is an active, non-atomic tracker snapshot, not a session ledger.
 * Counters are cumulative bytes for each still-active flow. No historical accumulation,
 * no extra network lookups, and no raw connection object escapes this parser. */
internal object RustActiveTraffic {
    private const val MAX_CONNECTIONS = 4096
    private const val MAX_OUTPUT_BYTES = 2 * 1024 * 1024
    private val uuid = Regex("[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}")
    private val packageName = Regex("[A-Za-z][A-Za-z0-9_]*(?:\\.[A-Za-z][A-Za-z0-9_]*)*")

    /** Per-node totals include closed flows, unlike the live connection list. */
    fun nodes(snapshot: JsonObject, checkpoint: () -> Unit): List<ActiveTrafficRankRow> {
        val proxies = snapshot["proxies"] as? JsonObject ?: controlError("invalid_statistics")
        if (proxies.size > MAX_CONNECTIONS) controlError("invalid_statistics")
        return proxies.mapNotNull { (name, value) ->
            checkpoint()
            val row = value as? JsonObject ?: controlError("invalid_statistics")
            val up = row.counter("upload")
            val down = row.counter("download")
            if (up == 0L && down == 0L) return@mapNotNull null
            if (name.length > ActiveTrafficRanking.MAX_NAME || !safeName(name) || '@' in name || '=' in name) {
                controlError("invalid_statistics")
            }
            ActiveTrafficRankRow(name, up, down)
        }.sortedWith(compareByDescending<ActiveTrafficRankRow> { it.bytes }.thenBy { it.name })
            .take(ActiveTrafficRanking.MAX_RANK)
    }

    fun parse(snapshot: JsonObject, checkpoint: () -> Unit = {}, includeIds: Boolean = false): String =
        project(snapshot, checkpoint, includeIds).toString()

    /** Keep the bounded document in memory through the ranking reducer. */
    fun project(snapshot: JsonObject, checkpoint: () -> Unit, includeIds: Boolean): JsonObject {
        val connections = snapshot["connections"] as? JsonArray ?: controlError("invalid_connections")
        if (connections.size > MAX_CONNECTIONS) controlError("too_many_connections")
        val ids = HashSet<String>(connections.size)
        val rows = ArrayList<JsonObject>(connections.size)
        var byteBound = 64 // envelope and array
        for (element in connections) {
            checkpoint()
            val row = element as? JsonObject ?: controlError("invalid_connections")
            val id = row.string("id")
            if (id == null || !uuid.matches(id) || !ids.add(id.lowercase(Locale.ROOT))) {
                controlError("invalid_connection_id")
            }
            val up = row.counter("upload")
            val down = row.counter("download")
            if (up == 0L && down == 0L) continue
            val metadata = row["metadata"] as? JsonObject ?: controlError("invalid_connections")
            val uid = (metadata["uid"] as? JsonPrimitive)?.takeUnless { it.isString }
                ?.intOrNull?.takeIf { it > 0 }
            // This is a candidate identity, not proof of a specific Android app:
            // the common reducer also verifies that PackageManager maps this UID
            // to exactly this package. Shared/unknown UIDs stay unattributed.
            val app = metadata.string("process")?.takeIf {
                uid != null && it.length <= 255 && packageName.matches(it)
            }.orEmpty()
            val host = host(metadata.string("host")) ?: host(metadata.string("sniffHost"))
                ?: if (metadata.string("dnsMode").equals("fake-ip", ignoreCase = true)) null
                else numericAddress(metadata.string("destinationIP"))
            val chains = row["chains"] as? JsonArray ?: controlError("invalid_connections")
            // In Meow TCP connection_chain reverses unwrapped hops; UDP tracking
            // builds once(leaf).chain(groups). The first entry is its recorded leaf,
            // not proof of physical egress or a measurement of every chain hop.
            val leaf = (chains.firstOrNull() as? JsonPrimitive)?.takeIf { it.isString }
                ?.content?.takeIf(::safeName).orEmpty()
            // 192 covers fixed field names, punctuation, UUID, UID and two
            // 19-digit counters. Package and canonical host are safe ASCII.
            // A JSON escape costs at most six bytes per UTF-16 code unit.
            byteBound += 192 + app.length + (host?.length ?: 0) + 6 * leaf.length
            rows.add(buildJsonObject {
                // Only the in-process ranking reducer may see a tracker id.
                if (includeIds) put("id", id)
                put("application", app)
                if (app.isNotEmpty() && uid != null) put("uid", uid)
                put("host", host.orEmpty())
                put("node", leaf)
                put("upload", up)
                put("download", down)
            })
        }
        val result = buildJsonObject {
            put("scope", "active")
            put("complete", true)
            put("entries", JsonArray(rows))
        }
        // Only a snapshot close to the limit needs an exact wire-size check.
        if (byteBound > MAX_OUTPUT_BYTES && result.toString().toByteArray(Charsets.UTF_8).size > MAX_OUTPUT_BYTES)
            controlError("too_many_connections")
        checkpoint()
        return result
    }

    private fun JsonObject.string(key: String): String? =
        (get(key) as? JsonPrimitive)?.takeIf { it.isString }?.content

    private fun JsonObject.counter(key: String): Long =
        (get(key) as? JsonPrimitive)?.takeUnless { it.isString }?.longOrNull
            ?.takeIf { it >= 0L } ?: controlError("invalid_connection_counter")

    private fun safeName(value: String): Boolean =
        value.length in 1..160 && value.none {
            Character.isISOControl(it) || Character.getType(it) == Character.FORMAT.toInt()
        } && !value.contains("://") && !value.contains('?') && !value.contains('#')

    private fun host(raw: String?): String? {
        val value = raw?.takeIf { it.length in 1..253 } ?: return null
        numericAddress(value)?.let { return it }
        // Never recover a host from arbitrary URL/userinfo/path/query text.
        if (value.any { it.isWhitespace() || it in "/\\@:#?%[]" || Character.isISOControl(it) }) return null
        return try {
            val ascii = IDN.toASCII(value.removeSuffix("."), IDN.USE_STD3_ASCII_RULES).lowercase(Locale.ROOT)
            ascii.takeIf { it.length in 1..253 && it.split('.').all { label ->
                label.length in 1..63 && !label.startsWith('-') && !label.endsWith('-')
            } }
        } catch (_: IllegalArgumentException) {
            null
        }
    }

    /** Parse literal IPv4 and IPv6 structurally without any DNS resolution. */
    private fun numericAddress(raw: String?): String? {
        val value = raw?.takeIf { it.length in 1..45 } ?: return null
        if (ipv4(value)) return value
        if (':' !in value || value.any { it !in "0123456789abcdefABCDEF:." }) return null
        val compressed = value.contains("::")
        val halves = value.split("::")
        if (halves.size != if (compressed) 2 else 1) return null
        val parts = halves.flatMap { if (it.isEmpty()) emptyList() else it.split(':') }
        var groups = 0
        for ((index, part) in parts.withIndex()) {
            if ('.' in part) {
                if (index != parts.lastIndex || !ipv4(part) || !value.endsWith(part)) return null
                groups += 2
            } else {
                if (part.length !in 1..4 || part.any { it !in "0123456789abcdefABCDEF" }) return null
                groups++
            }
        }
        return value.lowercase(Locale.ROOT).takeIf { if (compressed) groups < 8 else groups == 8 }
    }

    private fun ipv4(value: String): Boolean {
        val parts = value.split('.')
        return parts.size == 4 && parts.all { p ->
            p.length in 1..3 && p.all { it in '0'..'9' } &&
                (p.toIntOrNull() ?: -1) in 0..255
        }
    }
}
