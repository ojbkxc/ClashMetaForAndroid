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

    @Test fun fixedBadgeSlotAndPaddingFitWithoutHorizontalScaling() {
        for (width in listOf(2f, 10f, 40f, 120f, 240f)) {
            val slot = RouteCardLayout.compactBadgeSlot(width, 160f, 35f, 4f, stacked = true)
            val padding = RouteCardLayout.horizontalPadding(slot, 6f)
            assertTrue(slot >= 0f && slot <= width)
            assertTrue(padding >= 0f && 2f * padding <= slot)
        }
    }

    @Test fun onlyFooterSharesWidthWithBadge() {
        assertFalse(RouteCardLayout.stackFooterLatency(148f, 60f, 6f, 12f))
        assertTrue(RouteCardLayout.stackFooterLatency(88f, 60f, 6f, 12f))
        assertTrue(RouteCardLayout.stackFooterLatency(148f, 100f, 6f, 18f))
        assertFalse(RouteCardLayout.stackFooterLatency(20f, 0f, 6f, 18f))
    }
}
