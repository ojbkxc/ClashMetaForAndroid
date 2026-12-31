package com.github.kr328.clash

/** Volatile, bounded process-local admission; no Android or network dependency. */
internal data class HomeIpAttempt(
    val watchEpoch: Long,
    val key: ExitIpHomeScope,
    val generation: Long,
) {
    fun sameRoute(epoch: Long, g: Long, profile: String, mode: String, node: String) =
        watchEpoch == epoch && generation == g &&
            key.profile == profile && key.mode == mode && key.node == node
}

internal class HomeExitIpAttemptGate(
    private val limit: Int = 64,
    private val intervalMs: Long = 30_000L,
) {
    init { require(limit > 0 && intervalMs > 0) }
    class Preflight internal constructor(internal val issuedAt: Long)
    private val attempted = LinkedHashSet<HomeIpAttempt>()
    private var last: Long? = null
    private var current: Preflight? = null

    @Synchronized
    fun hasAttempted(match: (HomeIpAttempt) -> Boolean): Boolean = attempted.any(match)

    @Synchronized
    fun reserve(now: Long): Preflight? {
        if (now < 0) return null
        val prior = last
        // Monotonic and nonnegative: subtract only after checking order.
        if (prior != null && (now < prior || now - prior < intervalMs)) return null
        last = now
        return Preflight(now).also { current = it }
    }

    @Synchronized
    fun retireReservations() { current = null }

    /** Consume a slot only at the actual fetch boundary, not on a failed preflight. */
    @Synchronized
    fun commit(ticket: Preflight, key: HomeIpAttempt, now: Long): Boolean {
        if (current !== ticket) return false
        current = null
        if (now < ticket.issuedAt || now - ticket.issuedAt >= intervalMs || !attempted.add(key)) return false
        last = now
        if (attempted.size > limit) attempted.remove(attempted.first())
        return true
    }
}
