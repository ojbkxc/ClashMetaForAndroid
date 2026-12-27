package com.github.kr328.clash

import com.github.kr328.clash.design.model.LayoutGeometry
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class LayoutGeometryTest {
    @Test fun phonesAndNarrowSplitScreensKeepTheirOriginalGutters() {
        for (width in listOf(0, 240, 320, 360, 480, 600)) {
            assertEquals(LayoutGeometry.HorizontalGutters(20, 20),
                LayoutGeometry.readableGutters(width, 600, 20, 20))
        }
    }

    @Test fun widerWindowsCenterContentAndRecoverWhenResized() {
        for (width in listOf(601, 768, 1080, 1440)) {
            val gutters = LayoutGeometry.readableGutters(width, 600, 20, 20)
            assertEquals(560, width - gutters.start - gutters.end)
            assertTrue(kotlin.math.abs(gutters.start - gutters.end) <= 1)
        }
        assertEquals(LayoutGeometry.HorizontalGutters(20, 20), LayoutGeometry.readableGutters(320, 600, 20, 20))
    }

    @Test fun shortProxyWindowsAlwaysKeepSpaceForTheNodeList() {
        for (height in listOf(0, 1, 100, 180, 240, 300, 640, 1000)) {
            val limit = LayoutGeometry.proxyControlsLimit(height, 160)
            val leftForList = height - limit
            assertTrue(limit in 0..height)
            assertEquals(minOf(height / 2, 160), leftForList)
        }
    }
}
