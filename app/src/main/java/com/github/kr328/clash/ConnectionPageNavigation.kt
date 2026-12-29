package com.github.kr328.clash

import com.github.kr328.clash.core.model.ActiveConnectionPageWire

/** UI only retains the displayed sample page and navigation offsets, never connection history. */
internal class ConnectionPageNavigation {
    var current: ActiveConnectionPageWire? = null
        private set
    private val back = ArrayDeque<Int>()
    val hasPrevious get() = back.isNotEmpty()

    fun clear() { current = null; back.clear() }

    fun fresh(page: ActiveConnectionPageWire, sessionId: String, profileId: String): Boolean {
        clear()
        if (page.status != ActiveConnectionPageWire.Status.AVAILABLE || page.sessionId != sessionId ||
            page.profileId != profileId || page.offset != 0) return false
        current = page
        return true
    }

    fun nextOffset(): Int? = current?.nextOffset
    fun previousOffset(): Int? = back.lastOrNull()

    fun move(page: ActiveConnectionPageWire, forward: Boolean): Boolean {
        val prior = current ?: return false
        val expected = if (forward) nextOffset() else previousOffset()
        if (expected == null || page.status != ActiveConnectionPageWire.Status.AVAILABLE ||
            page.offset != expected || page.sessionId != prior.sessionId || page.profileId != prior.profileId ||
            page.sampleId != prior.sampleId || page.ownerEpoch != prior.ownerEpoch ||
            page.generation != prior.generation || page.engine != prior.engine ||
            page.sampledAtNanos != prior.sampledAtNanos || page.observedCount != prior.observedCount ||
            page.complete != prior.complete) return false
        if (forward) back.addLast(prior.offset) else back.removeLast()
        current = page
        return true
    }
}
