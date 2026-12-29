package com.github.kr328.clash

import com.github.kr328.clash.design.model.RegionSheetLayout
import com.github.kr328.clash.design.model.RouteRegionFilter
import com.github.kr328.clash.design.model.RouteRegionPreset
import org.junit.Assert.*
import org.junit.Test
import java.util.Locale

class RegionFilterPolishTest {
    @Test fun namedAndFlaggedNewCountriesShareOneRealCount() {
        val names = listOf("日本1", "🇯🇵 Tokyo 2", "加拿大01", "🇨🇦 CA 02", "🇨🇦 CA 02",
            "France3", "德国Frankfurt4", "Unknown")
        val counts = RouteRegionPreset.counts(names)
        assertEquals(7, counts[""])
        assertEquals(2, counts[RouteRegionPreset.Japan.pattern])
        assertEquals(2, counts["🇨🇦"])
        assertEquals(1, counts["🇫🇷"])
        assertEquals(1, counts["🇩🇪"])
        assertFalse(counts.keys.contains(RouteRegionPreset.HongKong.pattern))
        assertEquals(setOf("", RouteRegionPreset.Japan.pattern, "🇨🇦", "🇫🇷", "🇩🇪"), counts.keys)
        assertEquals("Canada", RouteRegionPreset.flagCountry("🇨🇦", Locale.ENGLISH))
        assertNull(RouteRegionPreset.flagCountry("🇿🇿"))
    }

    @Test fun dynamicNameDoesNotTurnArbitraryWordsIntoRegionMatches() {
        val germany = RouteRegionFilter("🇩🇪")
        assertTrue(germany.matches("DE-02"))
        assertTrue(germany.matches("Germany1"))
        assertTrue(germany.matches("德国2"))
        assertFalse(germany.matches("order-04"))
        assertFalse(germany.matches("delayed"))
        val india = RouteRegionFilter("🇮🇳")
        assertTrue(india.matches("India-1"))
        assertFalse(india.matches("Business-in-01"))
        assertTrue(germany.matches("ドイツ-01"))
        assertTrue(germany.matches("독일-02"))
        assertTrue(RouteRegionFilter(RouteRegionPreset.Japan.pattern).matches("Япония-03"))
        assertEquals(setOf(""), RouteRegionPreset.availablePatterns(emptyList()))
    }

    @Test fun disclosureDependsOnIndependentMeasuredWidthAndActuallyVisibleAction() {
        assertFalse(RegionSheetLayout.needsDisclosure(280, 0, 0))
        assertFalse(RegionSheetLayout.needsDisclosure(280, 280, 0))
        assertTrue(RegionSheetLayout.needsDisclosure(281, 280, 0))
        assertTrue(RegionSheetLayout.needsDisclosure(280, 280, 48))
        assertFalse(RegionSheetLayout.needsDisclosure(232, 280, 48))
        // The fixed rule-routing button consumes measured trailing space but
        // disclosure itself is deliberately excluded, avoiding oscillation.
        assertFalse(RegionSheetLayout.needsDisclosure(216, 280, 64))
        assertTrue(RegionSheetLayout.needsDisclosure(217, 280, 64))
        assertFalse(RegionSheetLayout.needsDisclosure(168, 280, 64 + 48))
        assertTrue(RegionSheetLayout.needsDisclosure(169, 280, 64 + 48))
    }

    @Test fun measuredGridAdaptsAcrossWidthsAndLargeFontsWithoutClippingCells() {
        for (width in listOf(320f, 360f, 393f, 412f)) for (scale in listOf(1f, 1.3f, 1.5f)) {
            val inner = width - 32f
            val columns = RegionSheetLayout.columns(inner, scale)
            assertTrue(columns in 1..3)
            assertTrue((inner - (columns - 1) * 8) / columns >= 120 * scale || columns == 1)
            assertTrue(columns <= RegionSheetLayout.columns(inner, 1f))
        }
        assertEquals(2, RegionSheetLayout.columns(320f - 32, 1f))
        assertEquals(1, RegionSheetLayout.columns(320f - 32, 1.5f))
    }
}
