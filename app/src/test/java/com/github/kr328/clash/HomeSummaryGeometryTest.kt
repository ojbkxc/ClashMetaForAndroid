package com.github.kr328.clash

import com.github.kr328.clash.design.model.HomeSummaryGeometry
import kotlin.math.roundToInt
import org.junit.Assert.*
import org.junit.Test

/** Geometry policy tests; not Android font/raster measurements. */
class HomeSummaryGeometryTest {
    private val widths = listOf(320, 360, 393, 412)
    private val fontScales = listOf(1f, 1.3f, 1.5f)

    @Test fun nodeTitleAndFreshLatencyNeverShareInsufficientWidth() {
        for (screen in widths) for (scale in fontScales) for (estimatedDelay in listOf(42, 64, 90)) {
            // Measured body width minus gutters, card padding, icon/chevron and gaps.
            val available = screen - 32 - 24 - 40 - 14
            val trailing = (estimatedDelay * scale).roundToInt()
            val minimum = (110 * scale).roundToInt()
            val result = HomeSummaryGeometry.arrange(available, trailing, minimum, 8)
            if (result.stacked) {
                assertEquals(available, result.primaryWidth)
                assertEquals(0, result.inlineGap)
            } else {
                assertTrue(result.primaryWidth >= minimum)
                assertEquals(available, result.primaryWidth + trailing + result.inlineGap)
            }
            assertTrue(available >= trailing)
        }
        assertTrue(HomeSummaryGeometry.arrange(210, 90, 165, 8).stacked)
        assertFalse(HomeSummaryGeometry.arrange(302, 64, 110, 8).stacked)
    }

    @Test fun subscriptionActionsRetainBoth48dpTouchTargetsAndReadableTitle() {
        for (screen in widths) for (scale in fontScales) for (trailing in listOf(48, 96)) {
            val available = screen - 32 - 24
            val minimum = ((if (trailing == 48) 50 else 28) + 112 * scale).roundToInt()
            val result = HomeSummaryGeometry.arrange(available, trailing, minimum, 8)
            if (result.stacked) {
                assertEquals(available, result.primaryWidth)
            } else {
                assertTrue(result.primaryWidth >= minimum)
                assertEquals(available, result.primaryWidth + trailing + result.inlineGap)
            }
        }
        assertTrue(HomeSummaryGeometry.arrange(264, 96, 196, 8).stacked)
        assertFalse(HomeSummaryGeometry.arrange(356, 96, 140, 8).stacked)
    }

    @Test fun rankingHeadingProtectsConnectionActionAtNarrowWidthsAndLargeText() {
        for (screen in widths) for (scale in fontScales) for (estimatedLabel in listOf(76, 128, 190)) {
            val available = screen - 32 - 24
            val trailing = ((estimatedLabel * scale).roundToInt() + 16).coerceAtMost(available)
            val minimum = (104 * scale).roundToInt()
            val result = HomeSummaryGeometry.arrange(available, trailing, minimum, 8)
            assertTrue(trailing >= 48)
            if (result.stacked) assertEquals(available, result.primaryWidth)
            else {
                assertTrue(result.primaryWidth >= minimum)
                assertEquals(available, result.primaryWidth + trailing + result.inlineGap)
            }
        }
        assertTrue(HomeSummaryGeometry.arrange(264, 208, 156, 8).stacked)
        assertFalse(HomeSummaryGeometry.arrange(356, 92, 104, 8).stacked)
    }

    @Test fun unknownLatencyDoesNotReserveAnyBlankSpace() {
        for (screen in widths) for (scale in fontScales) {
            val available = screen - 110
            val result = HomeSummaryGeometry.arrange(available, 0, (110 * scale).roundToInt(), 8)
            assertFalse(result.stacked)
            assertEquals(available, result.primaryWidth)
            assertEquals(0, result.inlineGap)
        }
    }

    @Test fun geometryCanHandleAnEmptyFirstMeasureAndExtremeConstraint() {
        assertEquals(0, HomeSummaryGeometry.arrange(0, 0, 110, 8).primaryWidth)
        assertTrue(HomeSummaryGeometry.arrange(48, 96, 110, 8).stacked)
        assertEquals(48, HomeSummaryGeometry.arrange(48, 96, 110, 8).primaryWidth)
    }
}
