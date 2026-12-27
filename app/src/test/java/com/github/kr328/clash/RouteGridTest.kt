package com.github.kr328.clash

import com.github.kr328.clash.design.model.RouteGrid
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class RouteGridTest {
    @Test fun onlyTwoAndThreeAreManualChoices() {
        for (legacy in listOf(-1, 0, 1, 2, 4, 8)) assertEquals(2, RouteGrid.preferred(legacy))
        assertEquals(3, RouteGrid.preferred(3))
        assertEquals(2, RouteGrid.columns(2, 720f, 1f))
        assertEquals(3, RouteGrid.columns(3, 304f, 1f))
    }

    @Test fun narrowPaneAndLargeTextFallbackToTwoNeverOneOrFour() {
        assertEquals(2, RouteGrid.columns(3, 0f, 1f))
        assertEquals(2, RouteGrid.columns(3, 304f, 1.5f))
        assertEquals(2, RouteGrid.columns(2, 344f, 2f))
        assertEquals(3, RouteGrid.columns(3, 720f, 2f))
    }

    @Test fun pinchIsDirectionalAndIgnoresJitter() {
        assertNull(RouteGrid.pinch(0f, 10f))
        assertNull(RouteGrid.pinch(100f, 110f))
        assertNull(RouteGrid.pinch(100f, 97f))
        assertEquals(3, RouteGrid.pinch(100f, 125f))
        assertEquals(2, RouteGrid.pinch(100f, 78f))
    }
}
