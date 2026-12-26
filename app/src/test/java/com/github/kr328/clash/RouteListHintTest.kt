package com.github.kr328.clash

import com.github.kr328.clash.design.model.RouteListHint
import com.github.kr328.clash.design.model.RouteRegionFilter
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class RouteListHintTest {
    @Test fun regionShortCodesDoNotMatchUnrelatedCountries() {
        val us = RouteRegionFilter("US|USA|United States|美国")
        for (name in listOf("Russia-01", "Australia-02", "Business route")) assertFalse(us.matches(name))
        for (name in listOf("US01", "usa-2", "线路-US", "Russia / US-3", "Premium United States", "美国专线"))
            assertTrue(us.matches(name))
        assertTrue(RouteRegionFilter("").matches("Anything"))
    }

    @Test fun loadingIsNotAnEmptySearch() {
        assertEquals(RouteListHint.Loading, RouteListHint.from(-1, -1, false, true))
        assertEquals(RouteListHint.Loading, RouteListHint.from(3, -1, false, true))
        assertEquals(RouteListHint.Loading, RouteListHint.from(3, 0, false, false))
    }

    @Test fun anEmptyGroupIsNotFixedByClearingSearch() {
        for (filter in listOf(true, false))
            assertEquals(RouteListHint.EmptyGroup, RouteListHint.from(0, 0, false, filter))
        assertEquals(RouteListHint.NoMatches, RouteListHint.from(3, 0, false, true))
    }

    @Test fun aReadFailureIsNotAFilterMissAndKeepsExistingRows() {
        assertEquals(RouteListHint.Failed, RouteListHint.from(-1, -1, true, false))
        assertEquals(RouteListHint.Failed, RouteListHint.from(3, 0, true, true))
        assertEquals(RouteListHint.None, RouteListHint.from(3, 2, true, true))
        assertEquals(RouteListHint.None, RouteListHint.from(3, 3, false, false))
    }
}
