package com.github.kr328.clash

import com.github.kr328.clash.design.model.RouteFilterViewport
import org.junit.Assert.*
import org.junit.Test

class RouteFilterViewportTest {
    @Test fun measurementAndSelectionRefreshesKeepViewportButFilterChangesReset() {
        val page = RouteFilterViewport()
        assertFalse(page.committed("", ""))
        repeat(19) { assertFalse(page.committed("", "")) }
        assertTrue(page.committed("region-A", ""))
        repeat(19) { assertFalse(page.committed("region-A", "")) }
        assertTrue(page.committed("region-A", "node"))
        assertFalse(page.committed("region-A", "node"))
        assertTrue(page.committed("", "node"))
        assertTrue(page.committed("", ""))
    }

    @Test fun eachPageKeepsItsOwnFilterAnchor() {
        val first = RouteFilterViewport()
        val second = RouteFilterViewport()
        assertFalse(first.committed("region-A", ""))
        assertFalse(second.committed("", ""))
        assertTrue(first.committed("region-B", ""))
        assertFalse(second.committed("", ""))
        assertFalse(first.committed("region-B", ""))
    }
}
