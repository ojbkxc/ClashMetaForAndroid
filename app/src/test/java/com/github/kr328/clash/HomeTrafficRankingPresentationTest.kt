package com.github.kr328.clash

import com.github.kr328.clash.core.model.ActiveTrafficRankRow
import com.github.kr328.clash.core.model.ActiveTrafficRanking
import com.github.kr328.clash.design.model.HomeTrafficRankingDisplay
import com.github.kr328.clash.design.model.HomeTrafficRankingPresentation
import org.junit.Assert.*
import org.junit.Test
import java.io.File

class HomeTrafficRankingPresentationTest {
    private fun sample(profile: String = "a", generation: Long = 1L, up: Long = 4L) =
        ActiveTrafficRanking(profile, generation, true, listOf(ActiveTrafficRankRow("fixture", up, 0)),
            emptyList(), emptyList(), sampled = true)

    @Test fun initialNoMeasurementStaysHiddenAndTransientFailureRetainsExactPriorSample() {
        val state = HomeTrafficRankingPresentation()
        state.confirmProfile("a")
        for (empty in listOf(null, sample(up = 0))) {
            state.observe(empty)
            assertNull(state.snapshot)
            assertFalse(state.live)
        }
        val measured = sample()
        state.observe(measured)
        assertSame(measured, state.snapshot)
        assertTrue(state.live)
        assertTrue(state.canOpenConnections("a", true))

        // The old Card called clear() directly after either result, hiding
        // previously displayed rows even in the same running scope.
        for (miss in listOf(null, sample(up = 0), null, sample(profile = "stale"))) {
            if (miss?.profileId != "stale") assertNull(HomeTrafficRankingDisplay.visibleSnapshot(miss))
            state.observe(miss)
            assertSame(measured, state.snapshot)
            assertFalse(state.live)
            assertFalse(state.canOpenConnections("a", true))
        }
        val fresh = sample(up = 5)
        state.observe(fresh)
        assertSame(fresh, state.snapshot)
        assertTrue(state.live)
        assertEquals(5L, state.snapshot!!.applications.single().bytes) // not sum of snapshots
    }

    @Test fun pauseAndReconnectKeepPreviousSampleButNeverClaimLivePriorGeneration() {
        val state = HomeTrafficRankingPresentation()
        state.confirmProfile("a")
        val measured = sample()
        state.observe(measured)
        repeat(5) { state.pause() }
        state.confirmProfile("a")
        state.observe(sample(generation = 2, up = 0))
        assertSame(measured, state.snapshot)
        assertFalse(state.live)
        val fresh = sample(generation = 2, up = 2)
        state.observe(fresh)
        assertSame(fresh, state.snapshot)
        assertTrue(state.live)
        assertFalse(state.canOpenConnections("a", false))
        assertFalse(state.canOpenConnections("b", true))
    }

    @Test fun uncertainProfileSuppressesOldRowsUntilVerifiedAndRealSwitchClearsCache() {
        val state = HomeTrafficRankingPresentation()
        state.confirmProfile("a")
        val measured = sample()
        state.observe(measured)
        state.invalidateProfileConfirmation()
        state.observe(sample(up = 999)) // queued read without confirmed identity
        assertNull(state.snapshot)
        assertFalse(state.live)
        state.confirmProfile("a")
        assertSame(measured, state.snapshot)
        assertFalse(state.live)
        state.invalidateProfileConfirmation()
        state.confirmProfile("b")
        assertNull(state.snapshot)
        state.observe(measured)
        assertNull(state.snapshot)
        val new = sample(profile = "b")
        state.observe(new)
        assertSame(new, state.snapshot)
        assertTrue(state.live)
        state.confirmProfile(null)
        assertNull(state.snapshot)
        assertFalse(state.live)
        state.confirmProfile("b")
        assertNull(state.snapshot)
    }

    @Test fun actualHomeWiringPausesWithoutClearAndConfirmsProfileEvenWhenDisconnected() {
        val repo = generateSequence(File(requireNotNull(System.getProperty("user.dir"))).canonicalFile) { it.parentFile }
            .first { it.resolve("settings.gradle.kts").isFile && it.resolve("design/src/main/res").isDirectory }
        val main = repo.resolve("app/src/main/java/com/github/kr328/clash/MainActivity.kt").readText()
        val design = repo.resolve("design/src/main/java/com/github/kr328/clash/design/MainDesign.kt").readText()
        assertTrue(main.substringAfter("private fun stopTrafficRanking()").substringBefore("private fun MainDesign.trafficRankingVisibleNow")
            .contains("design?.pauseTrafficRanking()"))
        assertTrue(main.contains("confirmTrafficRankingProfile(active?.takeIf { it.imported }?.uuid?.toString())"))
        assertTrue(main.substringAfter("override fun onProfileChanged()").substringBefore("override fun onProfileLoaded()")
            .contains("design?.invalidateTrafficRankingProfile()"))
        assertTrue(main.substringAfter("override fun onProfileLoaded()").substringBefore("override fun onServiceRecreated()")
            .contains("design?.invalidateTrafficRankingProfile()"))
        assertFalse(main.contains("clearTrafficRanking()"))
        assertFalse(design.contains("clearTrafficRanking()"))
        assertTrue(design.contains("fun pauseTrafficRanking() = binding.homeTrafficRanking.pause()"))
    }
}
