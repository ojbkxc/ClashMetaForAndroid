package com.github.kr328.clash.core

import com.github.kr328.clash.core.model.ActiveTrafficRanking
import com.github.kr328.clash.core.model.ActiveTrafficRankRow
import com.github.kr328.clash.core.model.saturatedAdd
import kotlinx.serialization.json.*
import java.net.IDN
import java.util.Locale
import java.util.UUID

/** Input is private, producer-bounded JSON in the core process, never over Binder. */
internal object ActiveTrafficReducer {
    const val MAX_RAW_BYTES = 2 * 1024 * 1024
    const val MAX_CONNECTIONS = 4096
    // PM lookups are Binder calls too; avoid unbounded polling work. Anything
    // that cannot be verified stays in the unknown bucket, never a guessed app.
    private const val MAX_PACKAGE_CHECKS = 128
    private val packageName = Regex("[A-Za-z][A-Za-z0-9_]*(\\.[A-Za-z][A-Za-z0-9_]*)*")
    private val domainLabel = Regex("[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?")
    private val ipv6Literal = Regex("[a-f0-9:.]+")

    private class Totals(var upload: Long = 0, var download: Long = 0) {
        fun add(up: Long, down: Long) {
            upload = saturatedAdd(upload, up)
            download = saturatedAdd(download, down)
        }
    }

    private fun JsonObject.text(key: String): String =
        (get(key) as? JsonPrimitive)?.takeIf { it.isString }?.content.orEmpty()
    private fun JsonObject.integer(key: String): Long? =
        (get(key) as? JsonPrimitive)?.takeUnless { it.isString }?.longOrNull
    private fun bounded(s: String) = s.length <= ActiveTrafficRanking.MAX_NAME &&
        s.none { it.isISOControl() || it in '\u202a'..'\u202e' || it in '\u2066'..'\u2069' }

    private fun host(s: String): String {
        if (s.isEmpty() || !bounded(s)) return ""
        val v = s.lowercase(Locale.ROOT)
        val literal = if (v.startsWith("[") && v.endsWith("]")) v.substring(1, v.length - 1) else v
        // No reverse lookup, URL parsing, IP substitution or userinfo.
        if (literal.contains(':')) return literal.takeIf { it.length <= 45 && ipv6Literal.matches(it) }.orEmpty()
        val ascii = try { IDN.toASCII(v.removeSuffix("."), IDN.USE_STD3_ASCII_RULES).lowercase(Locale.ROOT) }
        catch (_: IllegalArgumentException) { return "" }
        return ascii.takeIf { bounded(it) && it.split('.').all(domainLabel::matches) }.orEmpty()
    }

    private fun leaf(s: String): String =
        s.takeIf { bounded(it) && !it.contains("://") && it.none { c -> c == '@' || c == '?' || c == '=' } }.orEmpty()

    private fun top(map: Map<String, Totals>): List<ActiveTrafficRankRow> =
        map.entries.map { ActiveTrafficRankRow(it.key, it.value.upload, it.value.download) }
            .sortedWith(compareByDescending<ActiveTrafficRankRow> { it.bytes }.thenBy { it.name })
            .take(ActiveTrafficRanking.MAX_RANK)

    fun reduce(
        raw: String, profileId: String, generation: Long,
        window: ObservedTrafficWindow? = null,
        siteForHost: (String) -> String = { it },
        nodeTotals: List<ActiveTrafficRankRow>? = null,
        verifyApplication: (String, Int?) -> Boolean,
    ): ActiveTrafficRanking {
        require(raw.length <= MAX_RAW_BYTES && raw.toByteArray(Charsets.UTF_8).size <= MAX_RAW_BYTES)
        val document = Json.parseToJsonElement(raw) as? JsonObject ?: error("invalid active traffic sample")
        return reduceDocument(document, profileId, generation, window, siteForHost, nodeTotals, verifyApplication)
    }

    /** Only for a bounded producer projection inside core. External samples
     * must enter through reduce() and its byte and type checks. */
    internal fun reduceDocument(
        document: JsonObject, profileId: String, generation: Long,
        window: ObservedTrafficWindow?, siteForHost: (String) -> String,
        nodeTotals: List<ActiveTrafficRankRow>?, verifyApplication: (String, Int?) -> Boolean,
    ): ActiveTrafficRanking {
        val session = when (document.text("scope")) {
            "session" -> true
            "active" -> false
            else -> error("invalid ranking scope")
        }
        var complete = (document["complete"] as? JsonPrimitive)?.takeUnless { it.isString }?.booleanOrNull
            ?: error("invalid active traffic sample")
        val entries = document["entries"] as? JsonArray ?: error("invalid active traffic sample")
        require(entries.size <= MAX_CONNECTIONS)
        val apps = HashMap<String, Totals>()
        val sites = HashMap<String, Totals>()
        val nodes = HashMap<String, Totals>()
        val observed = if (!session && window != null) ArrayList<ObservedTrafficWindow.Flow>(entries.size) else null
        val verified = HashMap<Pair<String, Int?>, Boolean>()
        for (entry in entries) {
            val row = entry as? JsonObject ?: error("invalid active traffic row")
            val up = row.integer("upload")?.takeIf { it >= 0 } ?: error("invalid active traffic count")
            val down = row.integer("download")?.takeIf { it >= 0 } ?: error("invalid active traffic count")
            if (up == 0L && down == 0L) continue
            // Native session rows are independent aggregates. A site row must
            // never be counted again as empty app and node traffic.
            if (session) {
                val name = row.text("name")
                when (row.text("dimension")) {
                    "site" -> { sites.getOrPut(host(name), ::Totals).add(up, down); continue }
                    "node" -> { nodes.getOrPut(leaf(name), ::Totals).add(up, down); continue }
                    "app" -> Unit
                    else -> error("invalid ranking dimension")
                }
            }
            val candidate = row.text(if (session) "name" else "application").takeIf { bounded(it) && packageName.matches(it) }.orEmpty()
            val uid = row.integer("uid")?.takeIf { it in 1..Int.MAX_VALUE.toLong() }?.toInt()
            val app = if (candidate.isEmpty()) "" else {
                val key = candidate to uid
                val ok = verified[key] ?: if (verified.size >= MAX_PACKAGE_CHECKS) {
                    complete = false
                    false
                } else {
                    val result = verifyApplication(candidate, uid)
                    verified[key] = result
                    result
                }
                if (ok) candidate else ""
            }
            if (observed != null) {
                val hostname = host(row.text("host"))
                val site = if (hostname.isEmpty()) "" else siteForHost(hostname)
                observed.add(ObservedTrafficWindow.Flow(
                    UUID.fromString(row.text("id")), app, site, leaf(row.text("node")), up, down,
                ))
                continue
            }
            apps.getOrPut(app, ::Totals).add(up, down)
            if (!session) {
                sites.getOrPut(host(row.text("host")), ::Totals).add(up, down)
                nodes.getOrPut(leaf(row.text("node")), ::Totals).add(up, down)
            }
        }
        // Mutate the window only after validating the entire sample.
        if (window != null && observed != null) {
            return window.observe(profileId, generation, observed, complete, nodeTotals)
        }
        return ActiveTrafficRanking(profileId, generation, complete, top(apps), top(sites), top(nodes), sampled = !session)
    }
}
