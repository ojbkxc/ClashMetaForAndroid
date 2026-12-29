package com.github.kr328.clash

import org.junit.Assert.*
import org.junit.Test

class TrafficRankingPollGateTest {
    @Test fun limitsReadsToVisibleSingleFlightEveryThreeSeconds() {
        val gate = TrafficRankingPollGate()
        assertNull(gate.begin(0, "profile", false, false))
        assertNull(gate.begin(0, null, true, false))
        assertNull(gate.begin(0, "profile", true, true))
        assertNotNull(gate.begin(0, "profile", true, false))
        assertNull(gate.begin(2999, "profile", true, false))
        assertNull(gate.begin(3000, "profile", true, true))
        assertNotNull(gate.begin(3000, "profile", true, false))
    }

    @Test fun rejectsOldProfileAndHiddenOrInvalidatedReadbacks() {
        val gate = TrafficRankingPollGate()
        val ticket = requireNotNull(gate.begin(0, "p", true, false))
        assertTrue(gate.accepts(ticket, true, "p", "p"))
        assertTrue(gate.accepts(ticket, true, "p", null)) // unavailable is a real state
        assertFalse(gate.accepts(ticket, false, "p", "p"))
        assertFalse(gate.accepts(ticket, true, "q", "p"))
        assertFalse(gate.accepts(ticket, true, "p", "q"))
        gate.invalidate()
        assertFalse(gate.accepts(ticket, true, "p", "p"))
        assertNotNull(gate.begin(100, "p", true, false))
    }
}
