package com.github.kr328.clash

import com.github.kr328.clash.common.region.RouteRegionCatalog
import com.github.kr328.clash.common.region.RouteSubscriptionHint
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class HomeGlobeCatalogueTest {
    @Test fun sameOrderAndEligibilityAsFullCatalogue() {
        val names = listOf("美国香港混合线路", "日本东京1", "新加坡2", "日本东京1", "剩余流量：10 GiB", "未知")
        val expected = RouteRegionCatalog.build(names.filterNot(RouteSubscriptionHint::matches))!!.regionIds
        assertEquals(setOf("JP", "SG"), expected.toSet())
        assertEquals(expected, RouteRegionCatalog.homeRegionIds(names.reversed()))
        assertEquals(emptyList<String>(), RouteRegionCatalog.homeRegionIds(emptyList()))
    }

    @Test fun invalidInventoryNeverProducesPartialDots() {
        for (bad in listOf("", " ", "US\nJP", "a".repeat(513))) {
            assertNull(RouteRegionCatalog.homeRegionIds(listOf("日本东京1", bad)))
        }
        assertNull(RouteRegionCatalog.homeRegionIds(List(4097) { "剩余流量：10 GiB" }))
    }
}
