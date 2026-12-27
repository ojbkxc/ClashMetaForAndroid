package com.github.kr328.clash

import com.github.kr328.clash.design.model.RouteScope
import org.junit.Assert.*
import org.junit.Test

class RouteScopeTest {
    @Test fun noFallbackGroupInGlobalModeEvenWithLookalikes() {
        val groups = listOf("global", "Google", "GLOBAL")
        assertEquals(2, RouteScope.Global.initialPage(groups, "Google"))
        assertTrue(RouteScope.Global.allows("GLOBAL"))
        assertFalse(RouteScope.Global.allows("Google"))
        assertFalse(RouteScope.Global.allows("global"))
        assertEquals(-1, RouteScope.Global.initialPage(listOf("Google", "global"), "Google"))
    }

    @Test fun directNeverSelectsAndRuleRestoresRealGroup() {
        assertFalse(RouteScope.Direct.allows("GLOBAL"))
        assertFalse(RouteScope.Rule.allows(null))
        assertEquals(-1, RouteScope.Direct.initialPage(listOf("Proxy"), "Proxy"))
        assertEquals(1, RouteScope.Rule.initialPage(listOf("Google", "OpenAI"), "OpenAI"))
        assertEquals(0, RouteScope.Rule.initialPage(listOf("Google"), "missing"))
        assertEquals(-1, RouteScope.Rule.initialPage(emptyList(), "missing"))
    }

    @Test fun remembersRuleGroupAcrossGlobalAndDirectWithoutGuessing() {
        val groups = listOf("AI", "Media", "GLOBAL")
        assertEquals(2, RouteScope.Global.pageAfterTransition(RouteScope.Rule, groups, 1, "Media"))
        assertEquals(1, RouteScope.Rule.pageAfterTransition(RouteScope.Global, groups, 2, "Media"))
        assertEquals(1, RouteScope.Rule.pageAfterTransition(RouteScope.Direct, groups, 0, "Media"))
        assertEquals(-1, RouteScope.Direct.pageAfterTransition(RouteScope.Global, groups, 2, "Media"))
        assertEquals(-1, RouteScope.Global.pageAfterTransition(RouteScope.Rule, listOf("global"), 0, "global"))
        assertEquals(0, RouteScope.Rule.pageAfterTransition(RouteScope.Rule, groups, 0, "Media"))
    }
}
