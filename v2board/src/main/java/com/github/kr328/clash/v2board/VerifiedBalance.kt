package com.github.kr328.clash.v2board

/** Process-local verified metadata. Legacy persisted numeric zero is not evidence of a balance. */
internal class VerifiedBalance {
    data class Ticket internal constructor(val generation: Long)
    private var generation = 0L
    private var amount: Int? = null

    fun current(): Int? = amount
    fun begin(): Ticket = Ticket(++generation)
    fun clear() {
        generation++
        amount = null
    }
    fun invalidate(ticket: Ticket) {
        if (ticket.generation == generation) clear()
    }
    fun accept(ticket: Ticket, amountFen: Int): Boolean {
        if (ticket.generation != generation || amountFen < 0) return false
        amount = amountFen
        return true
    }
}
