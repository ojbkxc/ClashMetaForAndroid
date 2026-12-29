package com.github.kr328.clash.design.model

/** Main-thread entry request gate. An old request cannot launch after leaving
 * the proxy page, after a mode transition, or after a newer tap. */
class LocalPurposeEntryGate {
    class Ticket internal constructor()

    private var active: Ticket? = null
    val pending: Boolean get() = active != null

    fun request(): Ticket? {
        if (active != null) return null
        return Ticket().also { active = it }
    }

    fun isCurrent(ticket: Ticket): Boolean = active === ticket

    fun complete(ticket: Ticket) {
        if (isCurrent(ticket)) active = null
    }

    fun invalidate() {
        active = null
    }
}
