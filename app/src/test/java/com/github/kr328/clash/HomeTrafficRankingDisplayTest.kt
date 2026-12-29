package com.github.kr328.clash

import com.github.kr328.clash.design.model.HomeTrafficRankingDisplay
import org.junit.Assert.*
import org.junit.Test

class HomeTrafficRankingDisplayTest {
    @Test fun collapsedAndExpandedUseActualRowCountWithBound() {
        for (n in listOf(0, 1, 3, 4, 20, 500, 4096)) {
            assertEquals(minOf(n, 3), HomeTrafficRankingDisplay.visibleCount(n, false))
            assertEquals(minOf(n, 20), HomeTrafficRankingDisplay.visibleCount(n, true))
        }
    }

    @Test fun relativeBarNeverOverflowsForExtremeSampleCounters() {
        val max = Long.MAX_VALUE
        assertEquals(0, HomeTrafficRankingDisplay.progress(0, 0, 0, 0))
        assertEquals(1000, HomeTrafficRankingDisplay.progress(max, max, max, max))
        assertEquals(500, HomeTrafficRankingDisplay.progress(max, 0, max, max))
        assertEquals(0, HomeTrafficRankingDisplay.progress(-1, 1, max, max))
        assertEquals(1000, HomeTrafficRankingDisplay.progress(10, 10, 2, 2))
    }

    @Test fun unknownAndUntrustedDisplayNamesAreSafeAndBounded() {
        assertEquals("example.com", HomeTrafficRankingDisplay.safeName("example.com"))
        assertEquals("", HomeTrafficRankingDisplay.safeName("\n\t"))
        assertEquals("ab", HomeTrafficRankingDisplay.safeName("a\u202Eb"))
        assertEquals(128, HomeTrafficRankingDisplay.safeName("x".repeat(500)).length)
    }
}
