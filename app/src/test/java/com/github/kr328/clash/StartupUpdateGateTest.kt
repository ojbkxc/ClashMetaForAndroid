package com.github.kr328.clash

import org.junit.Assert.*
import org.junit.Test

class StartupUpdateGateTest {
    private val candidate = ReleasePolicy.Release("v2.0.3", 200006, "apk", "https://example.invalid")
    @Test fun reusedTagWithNewBuildReplacesIdlePromptAndRejectsSupersededMetadata() {
        val reissued = candidate.copy(code = 200007)
        val gate = StartupUpdateGate().checked(1000, candidate).checked(2000, reissued)
        assertFalse(gate.requiresUpdateFor(candidate, "2.0.3", 200003))
        assertTrue(gate.requiresUpdateFor(reissued, "2.0.3", 200003))
        assertFalse(gate.deferAfterInstallerFailure(reissued).requiresUpdateFor(reissued, "2.0.3", 200003))
        assertFalse(shouldKeepUpdatePrompt(candidate, reissued, true, true, false))
        assertTrue(shouldKeepUpdatePrompt(candidate, reissued, true, true, true))
    }

    @Test fun samePromptPreservesExistingInstallAndOnlyUpgradesOfflinePromptWhenSafe() {
        assertTrue(shouldKeepUpdatePrompt(candidate, candidate, true, true, false))
        assertTrue(shouldKeepUpdatePrompt(candidate, candidate, true, false, false))
        assertTrue(shouldKeepUpdatePrompt(candidate, candidate, false, false, false))
        assertFalse(shouldKeepUpdatePrompt(candidate, candidate, false, true, false))
        assertTrue(shouldKeepUpdatePrompt(candidate, candidate, false, true, true))
    }

    @Test fun overlappingStartupAndProfileEventsSettleIntoOneRetry() {
        val path = UpdatePathGeneration()
        val old = path.generation
        path.invalidateForRetry(48_000, 1, serviceBoundary = true)
        val boot = path.generation
        path.invalidateForRetry(48_500, 4, serviceBoundary = true)
        assertFalse(path.accepts(old))
        assertFalse(path.accepts(boot))
        assertEquals(1_000L, path.settleRemaining(49_500))
        assertNull(path.takeRetryReason(50_499))
        assertEquals(1, path.takeRetryReason(50_500))
        assertNull(path.takeRetryReason(50_501))
        val settled = path.generation
        path.invalidateForRetry(57_000, 2, serviceBoundary = false)
        assertFalse(path.accepts(settled))
        assertNull(path.takeRetryReason(58_999))
        assertEquals(2, path.takeRetryReason(59_000))
        assertNull(path.takeRetryReason(59_001))
    }

    @Test fun pathChangeBypassesCachedFailureButNotVerifiedFreshRelease() {
        val failed = StartupUpdateGate().checked(1000, null)
        val succeeded = StartupUpdateGate().checked(1000, candidate)
        assertFalse(failed.reuseMetadata(3000, 2999, manual = false, retryFailedMetadata = true))
        assertTrue(failed.reuseMetadata(3000, 2999, manual = false, retryFailedMetadata = false))
        assertTrue(succeeded.reuseMetadata(3000, 2999, manual = false, retryFailedMetadata = true))
        assertTrue(succeeded.requiresUpdate("2.0.3", 200003))
        val deferred = succeeded.deferAfterInstallerFailure(candidate)
        assertFalse(deferred.requiresUpdate("2.0.3", 200003))
        assertTrue(deferred.reconsiderDeferredOnReadyPath().requiresUpdate("2.0.3", 200003))
        assertTrue(deferred.reuseMetadata(3000, 2999, manual = false, retryFailedMetadata = true))
        assertFalse(succeeded.reuseMetadata(301_000, 300_999, manual = false, retryFailedMetadata = true))
        assertFalse(succeeded.reuseMetadata(3000, 2999, manual = true, retryFailedMetadata = false))
        // Concurrent callers waiting behind an in-flight check still share its result.
        assertTrue(succeeded.reuseMetadata(1001, 999, manual = true, retryFailedMetadata = false))
        // The old network's failure may finish while a new ready-path
        // request waits for the check lock. Do not reuse that failure.
        assertTrue(failed.reuseMetadata(1001, 999, manual = false, retryFailedMetadata = false))
        assertFalse(failed.reuseMetadata(1001, 999, manual = false, retryFailedMetadata = true))
        assertTrue(succeeded.reuseMetadata(1001, 999, manual = false, retryFailedMetadata = true))
    }

    @Test fun pathGenerationRejectsChecksAfterNodeOrPhysicalNetworkChanges() {
        val path = UpdatePathGeneration()
        assertFalse(path.observeRoute("profile", "Rule", "Japan"))
        val initial = path.generation
        assertFalse(path.observeRoute("profile", "Rule", "Japan"))
        assertTrue(path.accepts(initial))
        assertTrue(path.observeRoute("profile", "Rule", "US"))
        path.invalidate()
        assertFalse(path.accepts(initial))
        val changed = path.generation
        path.boundary()
        assertFalse(path.accepts(changed))
        assertFalse(path.observeRoute("other", "Global", "Japan"))
    }

    @Test fun preResponseTransportFailureSkipsOnlySameOriginList() {
        val timeout = java.net.SocketTimeoutException()
        assertEquals(1, MetadataTransportFailure.code(timeout))
        assertTrue(MetadataTransportFailure.skipSameOrigin(false, timeout))
        assertFalse(MetadataTransportFailure.skipSameOrigin(true, timeout))
        assertFalse(MetadataTransportFailure.skipSameOrigin(false, IllegalArgumentException()))
        assertEquals(4, MetadataTransportFailure.code(javax.net.ssl.SSLHandshakeException("fixture")))
    }

    @Test fun foregroundChecksRetryWithoutStartingOrHammeringVpn() {
        val failed = StartupUpdateGate().checked(1000, null)
        assertFalse(failed.foregroundCheckDue(61_000, false, true, 0))
        assertFalse(failed.foregroundCheckDue(60_999, true, true, 0))
        assertTrue(failed.foregroundCheckDue(61_000, true, true, 0))
        assertTrue(failed.foregroundCheckDue(3000, true, false, 0))
        assertFalse(failed.foregroundCheckDue(3000, true, false, 10_001))
        val known = StartupUpdateGate().checked(1000, candidate)
        assertFalse(known.foregroundCheckDue(300_999, true, true, 0))
        assertTrue(known.foregroundCheckDue(301_000, true, true, 0))
    }

    @Test fun explicitStopRevokesEvenAnAlreadyClaimedBootstrap() {
        val startup = StartupConnectionClaim()
        assertFalse(startup.canDispatch())
        assertTrue(startup.claim())
        assertTrue(startup.canDispatch())
        assertFalse(startup.claim())
        startup.suppress()
        assertFalse(startup.canDispatch())
        assertFalse(startup.claim())
    }

    @Test fun explicitStopBeforeClaimPreventsBootstrap() {
        val startup = StartupConnectionClaim()
        startup.suppress()
        assertFalse(startup.claim())
        assertFalse(startup.canDispatch())
    }

    @Test fun initialOrExpiredCheckRoutesToVisibleActivity() {
        assertFalse(StartupUpdateGate().allowBackgroundStart(0, "2.0.2", 200002))
        val latest = StartupUpdateGate().checked(1_000, candidate)
        assertTrue(latest.allowBackgroundStart(1_001, "2.0.3", 200006))
        assertFalse(latest.allowBackgroundStart(301_000, "2.0.3", 200006))
        assertFalse(latest.allowBackgroundStart(999, "2.0.3", 200006))
    }
    @Test fun verifiedNewerCandidateBlocksEvenSameTag() {
        val gate = StartupUpdateGate().checked(1_000, candidate)
        assertTrue(gate.requiresUpdate("2.0.3", 200003))
        assertFalse(gate.allowBackgroundStart(1_001, "2.0.3", 200003))
        val unrelated = candidate.copy(code = 200007)
        assertFalse(gate.deferAfterInstallerFailure(unrelated).allowBackgroundStart(1001,"2.0.3",200003))
        val deferred = gate.deferAfterInstallerFailure(candidate)
        assertTrue(deferred.allowBackgroundStart(1001,"2.0.3",200003))
        assertTrue(deferred.checked(3000,candidate).requiresUpdate("2.0.3",200003))
    }
    @Test fun unavailableMetadataPermitsBriefOfflineUse() {
        val failed = StartupUpdateGate().checked(1000, null)
        assertTrue(failed.allowBackgroundStart(1001, "2.0.2", 200002))
        assertFalse(failed.allowBackgroundStart(61000, "2.0.2", 200002))
    }
    @Test fun coldOrRequiredUpdateCanBootstrapProxyBeforeChecking() {
        val cold = StartupUpdateGate()
        assertTrue(cold.needsStartupConnection(1, "2.0.3", 200003))
        val known = cold.checked(1000, candidate)
        assertTrue(known.needsStartupConnection(1001, "2.0.3", 200003))
        assertFalse(known.needsStartupConnection(1001, "2.0.3", 200006))
        assertFalse(known.deferAfterInstallerFailure(candidate).needsStartupConnection(1001, "2.0.3", 200003))
        assertTrue(known.needsStartupConnection(301001, "2.0.3", 200006))
        val offline = cold.checked(1000, null)
        assertFalse(offline.needsStartupConnection(1001, "2.0.3", 200003))
        assertTrue(offline.needsStartupConnection(61000, "2.0.3", 200003))
    }
}
