package com.github.kr328.clash.design.model

/**
 * Main-thread request gate: one serialized worker consumes only the latest visible route.
 * A Binder read already in flight cannot be interrupted safely; its result is ignored
 * after a navigation, sort, network/profile invalidation or newer explicit refresh.
 */
class VisibleRouteLoad {
    class Ticket internal constructor(val index: Int, val pageEpoch: Long, val revision: Long)

    private var revision = 0L
    private var current: Ticket? = null
    private var pending = false

    fun request(index: Int, pageEpoch: Long, refresh: Boolean = false): Ticket? {
        if (index < 0) return null
        if (!refresh && current?.let { it.index == index && it.pageEpoch == pageEpoch } == true) return null
        return Ticket(index, pageEpoch, ++revision).also {
            current = it
            pending = true
        }
    }

    fun invalidate() {
        current = null
        pending = false
    }

    fun isCurrent(ticket: Ticket) = current == ticket

    fun isPending(index: Int) = current?.index == index && pending

    fun complete(ticket: Ticket) {
        if (isCurrent(ticket)) pending = false
    }
}
