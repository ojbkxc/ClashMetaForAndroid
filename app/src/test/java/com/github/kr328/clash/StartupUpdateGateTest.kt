package com.github.kr328.clash

import org.junit.Assert.*
import org.junit.Test

class StartupUpdateGateTest {
    private val candidate = ReleasePolicy.Release("v2.0.3", 200006, "apk", "https://example.invalid")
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
