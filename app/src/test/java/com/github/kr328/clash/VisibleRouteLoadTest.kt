package com.github.kr328.clash

import com.github.kr328.clash.design.model.VisibleRouteLoad
import org.junit.Assert.*
import org.junit.Test

class VisibleRouteLoadTest {
    @Test fun duplicateInitialVisitAndReadBackOnlyRequestOneFullGroup() {
        val gate = VisibleRouteLoad()
        val current = checkNotNull(gate.request(7, 0))
        assertNull(gate.request(7, 0))
        assertTrue(gate.isPending(7))
        gate.complete(current)
        assertFalse(gate.isPending(7))
        assertNull(gate.request(7, 0))
        assertTrue(gate.isCurrent(current))
    }

    @Test fun rapidNavigationOnlyRetainsNewestTicketEvenOnReturnToSameGroup() {
        val gate = VisibleRouteLoad()
        val first = checkNotNull(gate.request(0, 0))
        val middle = checkNotNull(gate.request(1, 1))
        val last = checkNotNull(gate.request(0, 2))
        assertFalse(gate.isCurrent(first))
        assertFalse(gate.isCurrent(middle))
        gate.complete(first)
        assertTrue(gate.isPending(0))
        assertTrue(gate.isCurrent(last))
        gate.complete(last)
        assertFalse(gate.isPending(0))
    }

    @Test fun pageEpochChangeForcesFreshReadEvenWhenIntermediateRequestsSkipped() {
        val gate = VisibleRouteLoad()
        val first = checkNotNull(gate.request(7, 0))
        gate.complete(first)
        val next = checkNotNull(gate.request(7, 2))
        assertFalse(gate.isCurrent(first))
        assertTrue(gate.isCurrent(next))
    }

    @Test fun invalidationAndExplicitRefreshRejectLateResponses() {
        val gate = VisibleRouteLoad()
        val first = checkNotNull(gate.request(3, 0))
        gate.invalidate()
        assertFalse(gate.isCurrent(first))
        val next = checkNotNull(gate.request(3, 0))
        val refresh = checkNotNull(gate.request(3, 0, refresh = true))
        gate.complete(next)
        assertFalse(gate.isCurrent(next))
        assertTrue(gate.isCurrent(refresh))
        assertTrue(gate.isPending(3))
        assertNull(gate.request(-1, 0))
    }
}
