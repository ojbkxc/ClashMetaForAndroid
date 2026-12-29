package com.github.kr328.clash

import com.github.kr328.clash.common.region.RouteRegionCatalog
import com.github.kr328.clash.common.region.RouteRegionFilter
import com.github.kr328.clash.common.region.RouteRegionPreset
import org.junit.Assert.*
import org.junit.Test
import java.util.Locale
import kotlin.random.Random

class RouteRegionIndexedClassifierTest {
    private val matchers by lazy {
        RouteRegionPreset.regionIdsInOrder().map { id ->
            id to RouteRegionFilter(requireNotNull(RouteRegionPreset.patternForRegionId(id)))
        }
    }
    private fun reference(name: String): String? = if (name.isBlank()) null else
        matchers.asSequence().filter { it.second.matches(name) }.map { it.first }.singleOrNull()

    @Test fun exactLegacyBoundaryAndMultilingualFixtures() {
        val fixtures = listOf("", "   ", "Unknown", "Business-in-01", "Russia", "South America", "Business US", "contact us",
            "US_01", "USA2", "JP03", "jpn", "jpJapan", "JapanJP", "ZUSUS_1", "USUS/US",
            "donor/order-04", "DE-02", "Deutschland", "ドイツ-01", "독일-02", "Япония-03",
            "🇭🇰 香港1", "中国香港", "香港 via US", "🇨🇦 JP", "🇨🇦🇯🇵", "🇿🇿", "NZ＆AU", "😀日本1😀",
            "台灣01", "臺北 2", "美國洛杉磯1", "São Paulo", "SÃO PAULO", "İstanbul", "ıstanbul", "Istanbul",
            "ſingapore", "Σσς", "İıIißẞ", "\uD801\uDC00", "\uD801\uDC28", "🇨🇦/CA", "🇬🇧 UK",
            "North Korea", "Korea", "日本｜美国", "Japan JAPAN Japan 1", "\uD800Japan\uDC00")
        for (name in fixtures) assertEquals("fixture: $name", reference(name), RouteRegionPreset.classifyUnique(name))
        for (id in RouteRegionPreset.regionIdsInOrder()) {
            val terms = RouteRegionPreset.explicitCountryTerms(id) + requireNotNull(RouteRegionPreset.patternForRegionId(id)).split('|')
            for (term in terms.distinct()) {
                for (name in listOf(term, "x${term}x", "🔸${term.lowercase(Locale.ROOT)}_01")) {
                    assertEquals("term fixture $name", reference(name), RouteRegionPreset.classifyUnique(name))
                }
            }
        }
    }
    @Test fun cachedBroadBrowseMatchesExactOldCountsIncludingAmbiguousLabels() {
        val names = listOf("🇭🇰 香港 via US", "🇨🇦 JP", "日本｜美国", "HK-JP", "JP03", "Japan(test)",
            "台灣01", "臺北2", "美國洛杉磯1", "ドイツ-01", "독일-02", "Япония-03", "Unknown",
            "Business-in-01", "North Korea", "🇿🇿", "South America", "JP-" + "x".repeat(300))
        val catalog = requireNotNull(RouteRegionCatalog.build(names))
        val expected = RouteRegionPreset.counts(names)
        assertEquals(expected, catalog.browseCountsByPattern())
        for ((pattern, _) in expected) for (name in names) {
            assertEquals("$pattern / $name", RouteRegionFilter(pattern).matches(name), catalog.browseMatches(name, pattern))
        }
        assertNull(catalog.regionId("HK-JP"))
        assertTrue(catalog.browseMatches("HK-JP", RouteRegionPreset.HongKong.pattern))
        assertTrue(catalog.browseMatches("HK-JP", RouteRegionPreset.Japan.pattern))
        assertFalse(catalog.browseMatches("JP03", "🇯🇵")) // only actual canonical chips
        assertFalse(catalog.browseMatches("unloaded JP", ""))
    }
    @Test fun deterministicLargeInventoryMatchesOriginalExactScan() {
        val rng = Random(47)
        val terms = RouteRegionPreset.regionIdsInOrder().flatMap { id ->
            RouteRegionPreset.explicitCountryTerms(id) + requireNotNull(RouteRegionPreset.patternForRegionId(id)).split('|')
        }.filter { it.isNotBlank() }.distinct()
        val names = List(4096) { n ->
            val raw = terms[rng.nextInt(terms.size)]
            val term = when(rng.nextInt(4)) {
                0 -> raw.lowercase(Locale.ROOT)
                1 -> raw.uppercase(Locale.ROOT)
                2 -> raw.mapIndexed { i,c -> if(i % 2 == 0) c.uppercaseChar() else c.lowercaseChar() }.joinToString("")
                else -> raw
            }
            val other = terms[rng.nextInt(terms.size)]
            when(rng.nextInt(6)) {
                0 -> "unknown-$n"
                1 -> "X${term}x-$n"
                2 -> "$term / $other-$n"
                3 -> "🇨🇦$term-$n"
                4 -> "-$term-$n"
                else -> "$term$n"
            }
        }
        val catalog = requireNotNull(RouteRegionCatalog.build(names))
        assertEquals(4096, catalog.allNames.size)
        for (name in names) {
            val expected = matchers.filter { it.second.matches(name) }.map { it.first }
            val actual = matchers.map { it.first }.filter { id ->
                catalog.browseMatches(name, requireNotNull(RouteRegionPreset.patternForRegionId(id)))
            }
            assertEquals("all legacy indexed results $name", expected, actual)
            assertEquals("unique indexed result $name", expected.singleOrNull(), RouteRegionPreset.classifyUnique(name))
            assertEquals("automatic indexed result $name", RouteRegionPreset.classifyAutomatic(name), catalog.regionId(name))
        }
        assertEquals(RouteRegionPreset.counts(names), catalog.browseCountsByPattern())
        val actualNames = names.toHashSet()
        val scope = names.filterIndexed { i, _ -> i % 3 == 0 } + "JP not in directory"
        assertEquals(RouteRegionPreset.counts(scope.filter { it in actualNames }), catalog.browseCountsByPattern(scope))
        assertTrue(catalog.regionIds.all { id -> catalog.members(id).all {
            reference(it) == id && RouteRegionPreset.classifyAutomatic(it) == id
        } })
        assertEquals(4096, catalog.countsByPattern()[""])
    }
}
