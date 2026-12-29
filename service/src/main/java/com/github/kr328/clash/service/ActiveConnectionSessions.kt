package com.github.kr328.clash.service

import com.github.kr328.clash.core.model.*
import java.util.UUID

/** Ephemeral single-screen lease. A late response cannot resurrect a closed,
 * expired, superseded, or changed-profile session. No storage or background sampler. */
internal class ActiveConnectionSessions(private val nowMs: () -> Long) {
    companion object { const val LEASE_MS = 45_000L }
    internal class Ticket internal constructor(
        val session: UUID, val scope: ConnectionScope, val prior: ActiveConnectionSnapshot?,
    ) {
        override fun toString() = "ActiveConnectionSessions.Ticket(<redacted>)"
    }
    private class Lease(val id: UUID, val scope: ConnectionScope, var expiresAt: Long) {
        var sample: ActiveConnectionSnapshot? = null
        var pending: Ticket? = null
    }
    private var lease: Lease? = null

    private fun expiry(): Long = nowMs().let { if (it > Long.MAX_VALUE - LEASE_MS) Long.MAX_VALUE else it + LEASE_MS }
    private fun current(id: UUID, scope: ConnectionScope?): Lease? {
        val l = lease?.takeIf { it.id == id } ?: return null
        if (nowMs() >= l.expiresAt || scope != l.scope) {
            lease = null
            return null
        }
        return l
    }

    @Synchronized fun open(id: UUID, scope: ConnectionScope) {
        lease = Lease(id, scope, expiry())
    }
    @Synchronized fun close(id: UUID) {
        if (lease?.id == id) lease = null
    }
    @Synchronized fun expire(id: UUID) {
        if (lease?.id == id && nowMs() >= (lease?.expiresAt ?: 0L)) lease = null
    }

    @Synchronized fun reserve(id: UUID, scope: ConnectionScope?): Ticket? {
        val l = current(id, scope) ?: return null
        if (l.pending != null) return null
        val t = Ticket(id, l.scope, l.sample)
        l.pending = t
        return t
    }

    @Synchronized fun publish(ticket: Ticket, scope: ConnectionScope?, sample: ActiveConnectionSnapshot?): Boolean {
        val l = current(ticket.session, scope) ?: return false
        if (l.pending !== ticket) return false
        l.pending = null
        if (sample == null || sample.token.scope != l.scope) {
            l.sample = null
            return false
        }
        l.sample = sample
        return true
    }

    @Synchronized fun cancel(ticket: Ticket) {
        val l = lease?.takeIf { it.id == ticket.session && it.pending === ticket } ?: return
        l.pending = null
        l.sample = null
    }

    /** A page can be serialized while the screen closes or refreshes.
     * Recheck the exact live token immediately before its IPC delivery. */
    @Synchronized fun acceptsPage(id: UUID, scope: ConnectionScope?, token: ConnectionSampleToken): Boolean {
        val l = current(id, scope) ?: return false
        return l.pending == null && l.sample?.token == token
    }

    @Synchronized fun page(
        id: UUID, scope: ConnectionScope?, sampleId: UUID?, offset: Int, pageSize: Int,
    ): ActiveConnectionsPage {
        val l = current(id, scope) ?: return ActiveConnectionsPage.Stale
        val s = l.sample ?: return ActiveConnectionsPage.Stale
        if (l.pending != null || sampleId != null && s.token.sampleId != sampleId) return ActiveConnectionsPage.Stale
        if (sampleId == null && offset != 0) return ActiveConnectionsPage.InvalidCursor
        return s.page(scope, ConnectionPageCursor(s.token, offset), pageSize)
    }
}
