package com.github.kr328.clash

import com.github.kr328.clash.common.region.RouteRegionCatalog
import com.github.kr328.clash.design.model.RouteRegionPreset
import org.junit.Assert.*
import org.junit.Test

class RouteRegionCatalogTest {
    @Test fun sameExistingCountriesAndLegacyIds() {
        val p = RouteRegionPreset.Japan
        assertEquals("JP", RouteRegionPreset.regionIdForPattern(p.legacyPattern))
        assertEquals("JP", RouteRegionPreset.regionIdForPattern(p.pattern))
        assertEquals("JP", RouteRegionPreset.regionIdForPattern("🇯🇵"))
        assertEquals(p.pattern, RouteRegionPreset.patternForRegionId("JP"))
        assertEquals("CA", RouteRegionPreset.regionIdForPattern("🇨🇦"))
        assertEquals("🇨🇦", RouteRegionPreset.patternForRegionId("CA"))
        assertNull(RouteRegionPreset.regionIdForPattern("Custom|🇨🇦"))
        assertNull(RouteRegionPreset.regionIdForPattern(""))
        assertNull(RouteRegionPreset.patternForRegionId("ZZ"))
        assertEquals("Custom|🇨🇦", RouteRegionPreset.canonical("Custom|🇨🇦"))
    }

    @Test fun strictUniqueMembershipAndCatalogScope() {
        val names = listOf("🇭🇰 香港1", "日本1", "東京 02", "🇨🇦 CA 02", "🇨🇦 CA 02",
            "🇭🇰 香港 via US", "🇨🇦 JP", "Unknown", "Business-in-01")
        val catalog = requireNotNull(RouteRegionCatalog.build(names))
        assertEquals(8, catalog.allNames.size)
        assertEquals(listOf("HK", "JP", "CA"), catalog.regionIds)
        assertEquals(listOf("🇭🇰 香港1"), catalog.members("HK"))
        assertEquals(listOf("日本1", "東京 02").sorted(), catalog.members("JP"))
        assertEquals(listOf("🇨🇦 CA 02"), catalog.members("CA"))
        for (name in listOf("🇭🇰 香港 via US", "🇨🇦 JP", "Unknown", "Business-in-01")) {
            assertNull(catalog.regionId(name))
            assertTrue(catalog.matches(name, null))
            assertFalse(catalog.matches(name, "HK"))
            assertFalse(catalog.matches(name, "JP"))
        }
        val counts = catalog.countsByPattern()
        assertEquals(8, counts[""])
        assertEquals(1, counts[RouteRegionPreset.HongKong.pattern])
        assertEquals(2, counts[RouteRegionPreset.Japan.pattern])
        assertEquals(1, counts["🇨🇦"])
        assertFalse(counts.containsKey(RouteRegionPreset.UnitedStates.pattern))
        val browse = catalog.browseCountsByPattern()
        assertEquals(RouteRegionPreset.counts(names), browse)
        assertTrue(catalog.browseMatches("🇨🇦 JP", "🇨🇦"))
        assertTrue(catalog.browseMatches("🇨🇦 JP", RouteRegionPreset.Japan.pattern))
        assertFalse(catalog.browseMatches("missing", ""))
        assertFalse(catalog.browseMatches("🇨🇦 JP", "custom|🇨🇦"))
        val scoped = catalog.countsByPattern(listOf("日本1", "日本1", "Unknown", "🇺🇸 not in catalogue"))
        assertEquals(mapOf("" to 2, RouteRegionPreset.Japan.pattern to 1), scoped)
    }

    @Test fun automaticEvidenceRequiresExplicitUniqueLabelButRetainsBroadBrowsing() {
        val names = listOf("contact us", "jp-1", "US-01", "JP03", "日本1", "United States 1",
            "🇺🇸 2", "Japan(test)", "HK-JP", "Hong Kong via US", "XJapanX", "USA2")
        val catalog = requireNotNull(RouteRegionCatalog.build(names))
        assertEquals(RouteRegionPreset.counts(names), catalog.browseCountsByPattern())
        assertTrue(catalog.browseMatches("contact us", RouteRegionPreset.UnitedStates.pattern))
        assertTrue(catalog.browseMatches("jp-1", RouteRegionPreset.Japan.pattern))
        for (name in listOf("contact us", "jp-1", "HK-JP", "Hong Kong via US", "XJapanX")) {
            assertNull(name, RouteRegionPreset.classifyAutomatic(name))
            assertNull(name, catalog.regionId(name))
        }
        for (name in listOf("US-01", "United States 1", "🇺🇸 2", "USA2")) assertEquals("US",catalog.regionId(name))
        for (name in listOf("JP03", "日本1", "Japan(test)")) assertEquals("JP",catalog.regionId(name))
    }

    @Test fun deterministicOrderAndBoundedInput() {
        val names = listOf("🇭🇰 2", "香港1", "日本1")
        val a = requireNotNull(RouteRegionCatalog.build(names))
        val b = requireNotNull(RouteRegionCatalog.build(names.reversed()))
        assertEquals(a.allNames, b.allNames)
        assertEquals(a.regionIds, b.regionIds)
        assertEquals(a.members("HK"), b.members("HK"))
        val mutable = names.toMutableList()
        val frozen = requireNotNull(RouteRegionCatalog.build(mutable))
        mutable.clear()
        assertEquals(a.allNames,frozen.allNames)
        assertTrue(runCatching { (frozen.allNames as MutableList).clear() }.isFailure)
        assertTrue(runCatching { (frozen.members("HK") as MutableList).clear() }.isFailure)
        assertTrue(runCatching { (frozen.regionIds as MutableList).clear() }.isFailure)
        assertEquals(mapOf("" to 0), requireNotNull(RouteRegionCatalog.build(emptyList())).countsByPattern())
        assertNull(RouteRegionCatalog.build(List(RouteRegionCatalog.MAX_STATIC_LEAVES + 1) { "node$it" }))
        assertNull(RouteRegionCatalog.build(listOf("n".repeat(RouteRegionCatalog.MAX_NAME_CHARS + 1))))
        assertNull(RouteRegionCatalog.build(listOf("node\nname")))
    }
}
