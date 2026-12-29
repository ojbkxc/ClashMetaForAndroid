package com.github.kr328.clash

import com.github.kr328.clash.design.model.ProxyCardInteraction
import com.github.kr328.clash.design.model.RouteCardTitle
import com.github.kr328.clash.design.model.RouteGrid
import org.junit.Assert.*
import org.junit.Test

class RouteCardTitleTest {
    // A deterministic stand-in for text metrics, not an Android screenshot.
    private fun measure(value: String): Float =
        value.codePoints().toArray().fold(0) { total, cp -> total + if (cp > 127 && cp != '…'.code) 2 else 1 }.toFloat()

    private fun title(name: String, width: Float, rows: Int = 1) =
        RouteCardTitle.fit(name, width, rows, ::measure)

    @Test fun longNodeNamesKeepTheDistinguishingSuffix() {
        for (width in listOf(6f, 8f, 10f, 14f)) {
            val one = title("高速美国洛杉矶入口1", width)
            val two = title("高速美国洛杉矶入口2", width)
            assertTrue(one, one.endsWith("1"))
            assertTrue(two, two.endsWith("2"))
            assertNotEquals(one, two)
            assertTrue(measure(one) <= width)
        }
        assertEquals("香港1", title("香港1", 12f))
        assertTrue(title("long-route-2025", 7f).endsWith("2025"))
    }

    @Test fun twoRowsKeepSuffixAndPreserveUnicodeBoundaries() {
        val value = title("日本东京超长入口🇯🇵线路102", 8f, 2)
        assertTrue(value, value.endsWith("102"))
        assertTrue(value.contains('\n'))
        assertTrue(value.split('\n').size <= 2)
        assertTrue(value.split('\n').all { measure(it) <= 8f })
        assertTrue(!value.contains('\uFFFD'))
        val ascii = title("north-latency-node-01", 6f, 2)
        assertTrue(ascii.endsWith("01"))
    }

    @Test fun widthsAndFontScalesUseAvailableActualColumns() {
        for (width in listOf(320f, 360f, 393f, 412f)) {
            for (font in listOf(1f, 1.3f, 1.5f)) {
                assertEquals(2, RouteGrid.columns(2, width - 24f, font))
                val actual = RouteGrid.columns(3, width - 24f, font)
                assertTrue(actual in 2..3)
                if (font == 1f) assertEquals(3, actual)
                val content = (width - 24f) / actual - if (actual == 3) 24f else 32f
                val check = 18f
                val budget = (content - check) / (if (actual == 3) 6f * font else 7f * font)
                val label = title("美国洛杉矶超长线路1", budget, if (font >= 1.3f) 2 else 1)
                assertTrue("$width/$font/$actual: $label", label.endsWith("1"))
                assertTrue(label.split('\n').all { measure(it) <= budget })
            }
        }
    }

    @Test fun transientReceiptsNeverPretendToConfirmSelectionOrBatchProgress() {
        val state = ProxyCardInteraction()
        state.selection("target")
        assertTrue(state.selecting("target", confirmed = false, selectable = true))
        assertFalse(state.selecting("active", confirmed = true, selectable = true))
        assertFalse(state.selecting("target", confirmed = true, selectable = true))
        assertFalse(state.selecting("target", confirmed = false, selectable = false))
        state.selection(null)
        assertFalse(state.selecting("target", confirmed = false, selectable = true))
        state.test("one")
        assertTrue(state.testing("one", remote = true))
        assertFalse(state.testing("two", remote = true))
        assertFalse(state.testing("one", remote = false))
        state.test("")
        assertFalse(state.testing("one", remote = true))
        assertFalse(state.testing("", remote = true))
    }
}
