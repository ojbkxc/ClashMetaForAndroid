package com.github.kr328.clash

/** Main-thread gate for asynchronous home reads. A new request wins over an
 * older one; lifecycle and profile events invalidate all in-flight results. */
internal class HomeReadbackGate {
    data class Ticket(val profileId: String, val epoch: Long, val sequence: Long)

    var epoch: Long = 0L
        private set
    private var sequence = 0L
    private var profileId: String? = null
    val activeProfileId: String? get() = profileId

    fun invalidate() { epoch++ }

    /** Returns true only when the previously confirmed route must be discarded. */
    fun attach(profileId: String?, serviceBoundary: Boolean = false): Boolean {
        val reset = this.profileId != profileId || serviceBoundary
        this.profileId = profileId
        if (reset) invalidate()
        return reset
    }

    fun begin(): Ticket? = profileId?.let { Ticket(it, epoch, ++sequence) }

    fun accepts(ticket: Ticket, returnedProfileId: String): Boolean =
        ticket.epoch == epoch && ticket.sequence == sequence && ticket.profileId == profileId &&
            returnedProfileId == ticket.profileId
}
