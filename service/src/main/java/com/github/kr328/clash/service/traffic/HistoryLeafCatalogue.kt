package com.github.kr328.clash.service.traffic

import com.github.kr328.clash.core.model.ConnectionScope

/** Ephemeral exact current-generation name catalogue. Only populated from an
 * existing actual proxy group response; never fetches an extra group/engine. */
internal class HistoryLeafCatalogue {
    private data class Snapshot(val scope: ConnectionScope, val names: Set<String>)
    private var current: Snapshot? = null
    @Synchronized
    fun remember(before: ConnectionScope?, after: ConnectionScope?, rows: List<Pair<String, Boolean>>) {
        if (before == null || before != after || rows.size > 4096 ||
            rows.map { it.first }.distinct().size != rows.size) {
            current = null; return
        }
        current = Snapshot(before, rows.asSequence().filter { !it.second }.map { it.first }
            .filter { it.isNotEmpty() && TrafficHistoryStore.labelOk(TrafficHistoryDimension.NODE, it) }.toSet())
    }
    @Synchronized fun rememberSelected(before: ConnectionScope?, after: ConnectionScope?, name: String?) {
        if (before == null || before != after) { current = null; return }
        if (current?.scope != before) current = Snapshot(before, emptySet())
        val snapshot = current ?: return
        if (name.isNullOrEmpty() || !TrafficHistoryStore.labelOk(TrafficHistoryDimension.NODE, name)) return
        if (name !in snapshot.names && snapshot.names.size < 4096)
            current = Snapshot(before, snapshot.names + name)
    }
    @Synchronized fun names(scope: ConnectionScope?): Set<String> {
        if (scope == null || current?.scope != scope) { current = null; return emptySet() }
        return current?.names.orEmpty().toSet()
    }
    @Synchronized fun invalidate() { current = null }
}
