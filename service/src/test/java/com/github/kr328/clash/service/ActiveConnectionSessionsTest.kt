package com.github.kr328.clash.service

import com.github.kr328.clash.core.model.*
import org.junit.Assert.*
import org.junit.Test
import java.util.UUID

class ActiveConnectionSessionsTest {
    private fun id(n: Int) = UUID(0, n.toLong())
    private val scope = ConnectionScope(ConnectionEngine.GO, id(1), id(2), 5L)
    private val caps = ConnectionDetailCapabilities(true, true, true, true, true, true)
    private var time = 100L
    private val sessions = ActiveConnectionSessions { time }

    private fun sample(n: Int = 11, scope: ConnectionScope = this.scope) =
        (ActiveConnectionSnapshot.create(ConnectionSampleToken(scope, id(n), n.toLong()), scope,
            caps, true, List(40) { ConnectionObservation(id(100 + it), counters = ConnectionCounters(1, 2)) })
        { _, _ -> false } as ConnectionSnapshotResult.Available).snapshot

    @Test fun sameSamplePagesAndRefreshPriorAreExact() {
        sessions.open(id(3), scope)
        val ticket = sessions.reserve(id(3), scope)!!
        assertNull(ticket.prior)
        assertNull(sessions.reserve(id(3), scope))
        assertTrue(sessions.publish(ticket, scope, sample()))
        val first = sessions.page(id(3), scope, null, 0, 32) as ActiveConnectionsPage.Available
        assertEquals(32, first.rows.size)
        val next = sessions.page(id(3), scope, first.token.sampleId, first.next!!.offset, 32) as ActiveConnectionsPage.Available
        assertEquals(8, next.rows.size)
        assertNull(next.next)
        val refresh = sessions.reserve(id(3), scope)!!
        assertEquals(first.token, refresh.prior!!.token)
        assertTrue(sessions.publish(refresh, scope, sample(12)))
        assertSame(ActiveConnectionsPage.Stale, sessions.page(id(3), scope, first.token.sampleId, 32, 32))
    }

    @Test fun lateResultCannotResurrectClosedOrReplacedView() {
        sessions.open(id(3), scope)
        val ticket = sessions.reserve(id(3), scope)!!
        sessions.close(id(3))
        assertFalse(sessions.publish(ticket, scope, sample()))
        assertSame(ActiveConnectionsPage.Stale, sessions.page(id(3), scope, null, 0, 32))
        sessions.open(id(4), scope)
        val replacement = sessions.reserve(id(4), scope)!!
        sessions.close(id(3)) // exit of older screen cannot clear new lease.
        assertFalse(sessions.publish(ticket, scope, sample()))
        assertTrue(sessions.publish(replacement, scope, sample(12)))
        assertTrue(sessions.page(id(4), scope, null, 0, 32) is ActiveConnectionsPage.Available)
    }

    @Test fun wrongScopeAndExpiryDropStoredData() {
        sessions.open(id(3), scope)
        val t = sessions.reserve(id(3), scope)!!
        assertTrue(sessions.publish(t, scope, sample()))
        assertSame(ActiveConnectionsPage.Stale,
            sessions.page(id(3), scope.copy(generation = 6L), null, 0, 32))
        assertNull(sessions.reserve(id(3), scope))
        sessions.open(id(4), scope)
        val pending = sessions.reserve(id(4), scope)!!
        time += ActiveConnectionSessions.LEASE_MS
        sessions.expire(id(4))
        assertFalse(sessions.publish(pending, scope, sample()))
        assertNull(sessions.reserve(id(4), scope))
    }

    @Test fun oldViewWithDifferentScopeCannotClearNewView() {
        val secondScope = scope.copy(generation = 6L)
        sessions.open(id(3), scope)
        val old = sessions.reserve(id(3), scope)!!
        sessions.open(id(4), secondScope)
        val newer = sessions.reserve(id(4), secondScope)!!
        assertFalse(sessions.publish(old, scope, sample()))
        assertTrue(sessions.publish(newer, secondScope, sample(scope = secondScope)))
        assertTrue(sessions.page(id(4), secondScope, null, 0, 32) is ActiveConnectionsPage.Available)
    }

    @Test fun serializedPageRejectedAfterCloseReplacementRefreshAndScopeChange() {
        sessions.open(id(3), scope)
        val ticket = sessions.reserve(id(3), scope)!!
        val first = sample()
        assertTrue(sessions.publish(ticket, scope, first))
        assertTrue(sessions.acceptsPage(id(3), scope, first.token))

        // A page read before another sample starts must not finish after it.
        val refresh = sessions.reserve(id(3), scope)!!
        assertFalse(sessions.acceptsPage(id(3), scope, first.token))
        val second = sample(12)
        assertTrue(sessions.publish(refresh, scope, second))
        assertFalse(sessions.acceptsPage(id(3), scope, first.token))
        assertTrue(sessions.acceptsPage(id(3), scope, second.token))
        sessions.close(id(3))
        assertFalse(sessions.acceptsPage(id(3), scope, second.token))

        sessions.open(id(4), scope)
        val replacement = sessions.reserve(id(4), scope)!!
        val third = sample(13)
        assertTrue(sessions.publish(replacement, scope, third))
        sessions.open(id(5), scope)
        val next = sessions.reserve(id(5), scope)!!
        val fourth = sample(14)
        assertTrue(sessions.publish(next, scope, fourth))
        assertFalse(sessions.acceptsPage(id(4), scope, third.token))
        assertTrue(sessions.acceptsPage(id(5), scope, fourth.token))
        assertFalse(sessions.acceptsPage(id(5), scope.copy(generation = 6), fourth.token))
    }

    @Test fun cancellationAndFailureDoNotKeepPreviousPage() {
        sessions.open(id(3), scope)
        val first = sessions.reserve(id(3), scope)!!
        assertTrue(sessions.publish(first, scope, sample()))
        val refresh = sessions.reserve(id(3), scope)!!
        sessions.cancel(refresh)
        assertSame(ActiveConnectionsPage.Stale, sessions.page(id(3), scope, null, 0, 32))
        val retry = sessions.reserve(id(3), scope)!!
        assertNull(retry.prior)
        assertFalse(sessions.publish(retry, scope, null))
        assertSame(ActiveConnectionsPage.Stale, sessions.page(id(3), scope, null, 0, 32))
    }
}
