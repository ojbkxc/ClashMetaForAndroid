package com.github.kr328.clash.design.model

/** One serialized write worker, one newest queued tap; never pretend a requested node is selected. */
class RouteSelectionGate {
    class Ticket internal constructor(val index: Int, val name: String, val pageEpoch: Long, internal val scope: Long)

    private var scope = 0L
    var latest: Ticket? = null
        private set

    fun request(index: Int, name: String, pageEpoch: Long, confirmed: String): Ticket? {
        if (index < 0 || name.isBlank()) return null
        val pending = latest
        if (pending != null && pending.index == index && pending.name == name && pending.pageEpoch == pageEpoch) return null
        // Do not drop a return tap to the old confirmed node while another write
        // is pending: the first write might already have reached the core.
        if (pending == null && confirmed == name) return null
        return Ticket(index, name, pageEpoch, scope).also { latest = it }
    }

    fun isInScope(ticket: Ticket, pageEpoch: Long): Boolean =
        ticket.scope == scope && ticket.pageEpoch == pageEpoch

    fun invalidate() {
        scope++
        latest = null
    }

    fun complete(ticket: Ticket) {
        if (latest === ticket) latest = null
    }
}
