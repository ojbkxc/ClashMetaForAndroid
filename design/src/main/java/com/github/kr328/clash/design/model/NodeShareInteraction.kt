package com.github.kr328.clash.design.model

/** An opaque, UI-scoped capability flow; never contains a share URI or credentials. */
class NodeShareInteraction {
    data class Target(val index: Int, val pageEpoch: Long, val name: String, val shareId: String, val testId: String)
    class Session internal constructor(val target: Target) {
        internal var capability: String? = null
        internal var resolved = false
        internal var exporting = false
    }

    var current: Session? = null
        private set

    fun begin(target: Target): Session {
        cancel()
        return Session(target).also { current = it }
    }

    fun isCurrent(session: Session): Boolean = current === session

    fun resolve(session: Session, ticket: String): Boolean {
        if (!isCurrent(session) || session.resolved || session.exporting) return false
        session.resolved = true
        session.capability = ticket.takeIf { it.isNotBlank() && session.target.shareId.isNotBlank() }
        return true
    }

    fun canShare(session: Session): Boolean =
        isCurrent(session) && session.resolved && !session.exporting && session.capability != null

    /** Only the positive confirmation consumes the capability, exactly once. */
    fun confirm(session: Session): String? {
        if (!canShare(session)) return null
        val ticket = session.capability
        session.capability = null
        session.exporting = true
        return ticket
    }

    fun canReveal(session: Session): Boolean = isCurrent(session) && session.exporting

    fun fail(session: Session) {
        if (isCurrent(session)) {
            session.capability = null
            session.exporting = false
            session.resolved = true
        }
    }

    fun cancel(session: Session? = current) {
        if (current === session) {
            session?.capability = null
            session?.exporting = false
            current = null
        }
    }
}
