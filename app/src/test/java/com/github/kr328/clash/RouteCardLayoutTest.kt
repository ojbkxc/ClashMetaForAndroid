package com.github.kr328.clash

import com.github.kr328.clash.design.model.RouteCardLayout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class RouteCardLayoutTest {
    @Test fun compactAndLargeTextUseAnIndependentLatencyLine() {
        assertFalse(RouteCardLayout.stackLatency(180f, 60f, 22f, 14f))
        assertTrue(RouteCardLayout.stackLatency(90f, 60f, 22f, 14f))
        assertTrue(RouteCardLayout.stackLatency(180f, 120f, 22f, 28f))
        assertFalse(RouteCardLayout.stackLatency(20f, 0f, 22f, 28f))
    }

    @Test fun longMeasuredValueNeverOverflowsTheAvailableBadgeWidth() {
        for (width in listOf(2f, 10f, 40f, 120f, 240f)) {
            val padding = RouteCardLayout.horizontalPadding(width, 6f)
            val scale = RouteCardLayout.latencyScale(width, padding, 160f)
            assertTrue(scale > 0f && scale <= 1f)
            assertTrue(padding + 160f * scale + padding <= width + .001f)
        }
        assertEquals(1f, RouteCardLayout.latencyScale(220f, 6f, 160f), .001f)
    }

    @Test fun onlyFooterSharesWidthWithBadge() {
        assertFalse(RouteCardLayout.stackFooterLatency(148f, 60f, 6f, 12f))
        assertTrue(RouteCardLayout.stackFooterLatency(88f, 60f, 6f, 12f))
        assertTrue(RouteCardLayout.stackFooterLatency(148f, 100f, 6f, 18f))
        assertFalse(RouteCardLayout.stackFooterLatency(20f, 0f, 6f, 18f))
    }
}
