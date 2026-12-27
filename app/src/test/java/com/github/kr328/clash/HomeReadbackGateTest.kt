package com.github.kr328.clash

import com.github.kr328.clash.service.model.HomeRouteReadback
import org.junit.Assert.*
import org.junit.Test

class HomeReadbackGateTest {
    @Test fun metadataRefreshForSameUuidDoesNotDiscardConfirmedRoute() {
        val gate = HomeReadbackGate()
        assertTrue(gate.attach("uuid-a"))
        val ticket = gate.begin()!!
        assertFalse(gate.attach("uuid-a"))
        assertTrue(gate.accepts(ticket, "uuid-a"))
    }

    @Test fun aDifferentUuidOrRestartRejectsPreviousReadbackEvenWhenNameMatches() {
        val gate = HomeReadbackGate()
        gate.attach("uuid-a")
        val old = gate.begin()!!
        assertTrue(gate.attach("uuid-b"))
        assertFalse(gate.accepts(old, "uuid-a"))
        val current = gate.begin()!!
        assertTrue(gate.accepts(current, "uuid-b"))
        assertFalse(gate.accepts(current, "uuid-a"))
        assertTrue(gate.attach("uuid-b", serviceBoundary = true))
        assertFalse(gate.accepts(current, "uuid-b"))
        assertTrue(gate.attach(null))
        assertNull(gate.begin())
    }

    @Test fun newestReadWinsAndLifecycleInvalidatesLateResults() {
        val gate = HomeReadbackGate()
        gate.attach("uuid")
        val old = gate.begin()!!
        val new = gate.begin()!!
        assertFalse(gate.accepts(old, "uuid"))
        assertTrue(gate.accepts(new, "uuid"))
        gate.invalidate()
        assertFalse(gate.accepts(new, "uuid"))
    }

    @Test fun selectedRuleGroupFollowsSavedGroupOrFirstFallback() {
        val groups = listOf("first", "second")
        assertEquals("second", HomeRouteReadback.ruleGroup(groups, "second"))
        assertEquals("first", HomeRouteReadback.ruleGroup(groups, "unknown"))
        assertNull(HomeRouteReadback.ruleGroup(emptyList(), "unknown"))
    }
}
