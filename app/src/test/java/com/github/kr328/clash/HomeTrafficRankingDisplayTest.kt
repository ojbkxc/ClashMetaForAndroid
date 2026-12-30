package com.github.kr328.clash

import com.github.kr328.clash.core.model.ActiveTrafficRankRow
import com.github.kr328.clash.core.model.ActiveTrafficRanking
import com.github.kr328.clash.design.model.HomeTrafficRankingDisplay
import org.junit.Assert.*
import org.junit.Test

class HomeTrafficRankingDisplayTest {
    private fun sample(
        apps: List<ActiveTrafficRankRow> = emptyList(),
        websites: List<ActiveTrafficRankRow> = emptyList(),
        nodes: List<ActiveTrafficRankRow> = emptyList(),
        profile: String = "profile-a",
        generation: Long = 1L,
        complete: Boolean = true,
    ) = ActiveTrafficRanking(profile, generation, complete, apps, websites, nodes)

    @Test fun startupUnavailableEmptyAndZeroOnlyNeverDisplay() {
        assertNull(HomeTrafficRankingDisplay.visibleSnapshot(null))
        assertNull(HomeTrafficRankingDisplay.visibleSnapshot(sample()))
        val zero = ActiveTrafficRankRow("example.test", 0L, 0L)
        assertNull(HomeTrafficRankingDisplay.visibleSnapshot(sample(listOf(zero), listOf(zero), listOf(zero))))
        assertNull(HomeTrafficRankingDisplay.visibleSnapshot(sample(complete = false)))
        assertTrue(HomeTrafficRankingDisplay.positiveRows(listOf(zero)).isEmpty())
    }

    @Test fun positiveMeasuredBytesInAnyCategoryShowWithoutZeroRows() {
        val zero = ActiveTrafficRankRow("zero", 0L, 0L)
        val up = ActiveTrafficRankRow("com.example", 1L, 0L)
        val down = ActiveTrafficRankRow("example.test", 0L, 1L)
        val large = ActiveTrafficRankRow("node", Long.MAX_VALUE, Long.MAX_VALUE)
        val unknown = ActiveTrafficRankRow("", 0L, 42L)
        for (observation in listOf(
            sample(apps = listOf(up)), sample(websites = listOf(down)),
            sample(nodes = listOf(large)), sample(apps = listOf(unknown), complete = false),
        )) {
            // Preserve true counts (and an explicit partial/unknown label), not
            // fabricated statistics or a different copy of the observation.
            assertSame(observation, HomeTrafficRankingDisplay.visibleSnapshot(observation))
        }
        assertEquals(listOf(up, down, large, unknown),
            HomeTrafficRankingDisplay.positiveRows(listOf(zero, up, down, zero, large, unknown)))
    }

    @Test fun lifecycleAndProfileEpochRejectLateSamplesAndAllowFreshPositiveRecovery() {
        val gate = TrafficRankingPollGate()
        val positive = sample(apps = listOf(ActiveTrafficRankRow("fixture", 4L, 0L)))
        assertNull(gate.begin(0L, null, true, false)) // not connected
        val oldTicket = requireNotNull(gate.begin(0L, "profile-a", true, false))
        assertNotNull(HomeTrafficRankingDisplay.visibleSnapshot(positive))
        gate.invalidate() // disconnect/profile reload, presentation clear()
        assertNull(HomeTrafficRankingDisplay.visibleSnapshot(null))
        assertFalse(gate.accepts(oldTicket, true, "profile-a", "profile-a"))
        val next = requireNotNull(gate.begin(1L, "profile-b", true, false))
        assertFalse(gate.accepts(next, true, "profile-b", "profile-a"))
        assertTrue(gate.accepts(next, true, "profile-b", "profile-b"))
        assertNull(HomeTrafficRankingDisplay.visibleSnapshot(sample(profile = "profile-b", generation = 2L)))
        val recovered = positive.copy(profileId = "profile-b", generation = 2L)
        assertSame(recovered, HomeTrafficRankingDisplay.visibleSnapshot(recovered))
        assertFalse(gate.accepts(next, false, "profile-b", "profile-b")) // stopped/focus lost
        assertNull(HomeTrafficRankingDisplay.visibleSnapshot(null)) // failed follow-up
    }

    @Test fun connectionsActionNeedsVisiblePositiveRankingOfCurrentProfile() {
        val row = ActiveTrafficRankRow("fixture", 1, 0)
        for (positive in listOf(sample(apps = listOf(row)), sample(websites = listOf(row)),
            sample(nodes = listOf(row)), sample(apps = listOf(row), complete = false))) {
            assertTrue(HomeTrafficRankingDisplay.canOpenConnections(positive, "profile-a", true))
            assertFalse(HomeTrafficRankingDisplay.canOpenConnections(positive, "profile-b", true))
            assertFalse(HomeTrafficRankingDisplay.canOpenConnections(positive, null, true))
            assertFalse(HomeTrafficRankingDisplay.canOpenConnections(positive, "profile-a", false))
        }
        for (empty in listOf(null, sample(), sample(complete = false),
            sample(apps = listOf(ActiveTrafficRankRow("zero", 0, 0))))) {
            assertFalse(HomeTrafficRankingDisplay.canOpenConnections(empty, "profile-a", true))
        }
    }

    @Test fun collapsedAndExpandedUseActualRowCountWithBound() {
        for (n in listOf(0, 1, 3, 4, 5, 6, 20, 500, 4096)) {
            assertEquals(minOf(n, 5), HomeTrafficRankingDisplay.visibleCount(n, false))
            assertEquals(minOf(n, 20), HomeTrafficRankingDisplay.visibleCount(n, true))
        }
    }

    @Test fun relativeBarNeverOverflowsForExtremeSampleCounters() {
        val max = Long.MAX_VALUE
        assertEquals(0, HomeTrafficRankingDisplay.progress(0, 0, 0, 0))
        assertEquals(1000, HomeTrafficRankingDisplay.progress(max, max, max, max))
        assertEquals(500, HomeTrafficRankingDisplay.progress(max, 0, max, max))
        assertEquals(20, HomeTrafficRankingDisplay.progress(0, 1, max, max))
        assertEquals(0, HomeTrafficRankingDisplay.progress(0, 0, max, max))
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
