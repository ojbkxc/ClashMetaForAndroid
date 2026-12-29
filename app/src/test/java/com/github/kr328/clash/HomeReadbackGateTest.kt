package com.github.kr328.clash

import com.github.kr328.clash.design.model.RouteScope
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

    private fun assertHomeAndProxyGroup(
        expected: String?, groups: List<String>, manual: Set<String>, saved: String
    ) {
        assertEquals(expected, HomeRouteReadback.ruleGroup(groups, manual, saved))
        val page = RouteScope.Rule.preferredRulePage(groups, manual, saved)
        assertEquals(expected, groups.getOrNull(page))
    }

    @Test fun automaticGroupsListedFirstDoNotOverrideTheManualGroupShownOnTheProxyPage() {
        // Synthetic labels only: group membership, not display language or a country keyword,
        // decides which selector supplies the read-only home title.
        val groups = listOf("延迟优选", "后备", "GLOBAL", "手选甲", "手选乙")
        val manual = setOf("GLOBAL", "手选甲", "手选乙")
        for (saved in listOf("", "已删除", "延迟优选", "GLOBAL")) {
            assertHomeAndProxyGroup("手选甲", groups, manual, saved)
        }
        assertHomeAndProxyGroup("手选乙", groups, manual, "手选乙")
        assertHomeAndProxyGroup("手选乙", groups.reversed(), manual, "")
    }

    @Test fun subscriptionsWithoutManualGroupsKeepTheSavedOrFirstAvailableGroup() {
        val groups = listOf("优选甲", "后备乙")
        assertHomeAndProxyGroup("后备乙", groups, emptySet(), "后备乙")
        assertHomeAndProxyGroup("优选甲", groups, emptySet(), "已删除")
        assertHomeAndProxyGroup(null, emptyList(), emptySet(), "")
    }
}
