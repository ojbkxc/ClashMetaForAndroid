package com.github.kr328.clash.core

import com.github.kr328.clash.core.model.ActiveTrafficRanking
import com.github.kr328.clash.core.model.ActiveTrafficRankRow
import com.github.kr328.clash.core.model.saturatedAdd
import java.util.UUID

/**
 * Owned by one Rust controller endpoint. Only high water marks and bounded totals
 * survive a read. Stops and restarts retire the endpoint, including this window.
 * A connection which starts and ends between reads cannot be attributed here.
 */
internal class ObservedTrafficWindow {
    data class Flow(val id: UUID, val app: String, val site: String, val node: String, val up: Long, val down: Long)

    private class Counts(var up: Long = 0L, var down: Long = 0L)
    private class Axis(private val limit: Int) {
        private val totals = HashMap<String, Counts>()
        var truncated = false
            private set

        fun add(key: String, up: Long, down: Long) {
            val name = if (key.isNotEmpty() && totals.size >= limit && key !in totals) {
                truncated = true
                ""
            } else key
            val counts = totals.getOrPut(name, ::Counts)
            counts.up = saturatedAdd(counts.up, up)
            counts.down = saturatedAdd(counts.down, down)
        }

        fun top() = totals.map { (name, c) -> ActiveTrafficRankRow(name, c.up, c.down) }
            .sortedWith(compareByDescending<ActiveTrafficRankRow> { it.bytes }.thenBy { it.name })
            .take(ActiveTrafficRanking.MAX_RANK)
    }

    private class Session(val profile: String, val generation: Long) {
        val previous = LinkedHashMap<UUID, Counts>(64, 0.75f, true)
        val apps = Axis(256)
        val sites = Axis(2048)
        val nodes = Axis(512)
        var counterReset = false
        var lastNodes: List<ActiveTrafficRankRow>? = null
    }

    private var session: Session? = null

    @Synchronized
    fun observe(
        profile: String, generation: Long, flows: List<Flow>, complete: Boolean,
        nodeTotals: List<ActiveTrafficRankRow>?,
    ): ActiveTrafficRanking {
        val current = session?.takeIf { it.profile == profile && it.generation == generation }
            ?: Session(profile, generation).also { session = it }
        with(current) {
            for (flow in flows) {
                val last = previous.getOrPut(flow.id, ::Counts)
                val up = flow.up - last.up
                val down = flow.down - last.down
                if (up < 0 || down < 0) counterReset = true
                if (up <= 0 && down <= 0) continue
                last.up = maxOf(last.up, flow.up)
                last.down = maxOf(last.down, flow.down)
                apps.add(flow.app, maxOf(up, 0), maxOf(down, 0))
                sites.add(flow.site, maxOf(up, 0), maxOf(down, 0))
                nodes.add(flow.node, maxOf(up, 0), maxOf(down, 0))
            }
            // Retain every active id and a bounded tail of recently absent ids.
            val oldest = previous.keys.iterator()
            while (previous.size > 2 * ActiveTrafficReducer.MAX_CONNECTIONS) {
                oldest.next()
                oldest.remove()
            }
            // /statistics already includes active bytes. Never add tracker deltas
            // to it or sum the separate hops of a chained route into one bill.
            if (!nodeTotals.isNullOrEmpty()) lastNodes = nodeTotals
            val staleNodes = lastNodes != null && nodeTotals.isNullOrEmpty()
            return ActiveTrafficRanking(
                profile, generation,
                complete && !counterReset && !apps.truncated && !sites.truncated &&
                    !(if (lastNodes == null) nodes.truncated else staleNodes),
                apps.top(), sites.top(), lastNodes ?: nodes.top(),
                sampled = true, sessionNodes = lastNodes != null,
            )
        }
    }
}
