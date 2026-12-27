package com.github.kr328.clash

import com.github.kr328.clash.design.model.RouteTestContext
import org.junit.Assert.*
import org.junit.Test

class RouteTestContextTest {
    @Test fun originalTapRemainsCurrentOnlyInSamePageAndRuntimeScope() {
        val origin = RouteTestContext(pageEpoch = 4, scopeEpoch = 7)
        assertTrue(origin.matches(4, 7))
        assertFalse(origin.matches(5, 7)) // another group
        assertFalse(origin.matches(6, 7)) // back to same group after navigation
        assertFalse(origin.matches(4, 8)) // profile or mode changed even on same page
    }
}
