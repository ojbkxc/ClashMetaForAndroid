package com.github.kr328.clash

/** Independent cadence + epoch; never moves the main mode-readback sequence. Main thread only. */
internal class TrafficRankingPollGate {
    data class Ticket(val profile: String, val epoch: Long)
    private var epoch = 0L
    private var due = 0L

    fun invalidate() {
        epoch++
        due = 0L
    }

    fun begin(now: Long, profile: String?, visible: Boolean, busy: Boolean): Ticket? {
        if (!visible || busy || profile == null || now < due) return null
        due = now + 3000L
        return Ticket(profile, epoch)
    }

    fun accepts(ticket: Ticket, visible: Boolean, profile: String?, returnedProfile: String?): Boolean =
        visible && ticket.epoch == epoch && profile == ticket.profile &&
            (returnedProfile == null || returnedProfile == ticket.profile)
}
