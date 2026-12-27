package com.github.kr328.clash

import com.github.kr328.clash.design.model.RouteSelectionGate
import org.junit.Assert.*
import org.junit.Test

class RouteSelectionGateTest {
    @Test fun newestTapWinsWithoutDroppingRealEarlierWrite() {
        val gate = RouteSelectionGate()
        val first = checkNotNull(gate.request(0, "B", 1, "A"))
        val middle = checkNotNull(gate.request(0, "C", 1, "A"))
        val last = checkNotNull(gate.request(0, "A", 1, "A"))
        assertSame(last, gate.latest)
        assertTrue(gate.isInScope(first, 1))
        assertNotSame(middle, gate.latest)
        // Completing an older write must not clear the newest pending request.
        gate.complete(first)
        assertSame(last, gate.latest)
        gate.complete(last)
        assertNull(gate.latest)
    }

    @Test fun noDuplicateConfirmedOrPendingWrite() {
        val gate = RouteSelectionGate()
        assertNull(gate.request(0, "A", 5, "A"))
        val first = checkNotNull(gate.request(0, "B", 5, "A"))
        assertNull(gate.request(0, "B", 5, "A"))
        gate.complete(first)
        assertNull(gate.request(0, "B", 5, "B"))
    }

    @Test fun pageOrProfileReplacementInvalidatesOldTapIncludingRapidReturn() {
        val gate = RouteSelectionGate()
        val old = checkNotNull(gate.request(0, "B", 1, "A"))
        assertFalse(gate.isInScope(old, 2))
        val replacement = checkNotNull(gate.request(0, "B", 2, "A"))
        gate.invalidate()
        assertNull(gate.latest)
        assertFalse(gate.isInScope(replacement, 2))
        val fresh = checkNotNull(gate.request(0, "B", 2, "A"))
        gate.complete(old)
        assertSame(fresh, gate.latest)
    }
}
