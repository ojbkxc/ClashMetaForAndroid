package com.github.kr328.clash.service.traffic

import com.github.kr328.clash.core.model.ConnectionScope
import java.util.Collections

/** Ephemeral exact current-generation name catalogue. Only populated from an
 * existing actual proxy group response; never fetches an extra group/engine. */
internal class HistoryLeafCatalogue {
    private data class Snapshot(val scope: ConnectionScope, val names: Set<String>)
    private var current: Snapshot? = null
    @Synchronized
    fun remember(before: ConnectionScope?, after: ConnectionScope?, rows: List<Pair<String, Boolean>>) {
        if (before == null || before != after || rows.size > 4096) {
            current = null; return
        }
        val seen = HashSet<String>(rows.size)
        val leaves = LinkedHashSet<String>()
        for ((name, group) in rows) {
            if (!seen.add(name)) { current = null; return }
            if (!group && name.isNotEmpty() && TrafficHistoryStore.labelOk(TrafficHistoryDimension.NODE, name))
                leaves.add(name)
        }
        // Publish only a frozen snapshot. A foreground capture can safely reuse
        // this exact set without cloning up to 4096 names on every poll.
        current = Snapshot(before, Collections.unmodifiableSet(leaves))
    }
    @Synchronized fun rememberSelected(before: ConnectionScope?, after: ConnectionScope?, name: String?) {
        if (before == null || before != after) { current = null; return }
        if (current?.scope != before) current = Snapshot(before, emptySet())
        val snapshot = current ?: return
        if (name.isNullOrEmpty() || !TrafficHistoryStore.labelOk(TrafficHistoryDimension.NODE, name)) return
        if (name !in snapshot.names && snapshot.names.size < 4096)
            current = Snapshot(before, Collections.unmodifiableSet(LinkedHashSet(snapshot.names).apply { add(name) }))
    }
    @Synchronized fun names(scope: ConnectionScope?): Set<String> {
        if (scope == null || current?.scope != scope) { current = null; return emptySet() }
        return current?.names.orEmpty()
    }
    @Synchronized fun invalidate() { current = null }
}
