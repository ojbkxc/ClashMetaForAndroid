package com.github.kr328.clash

import com.github.kr328.clash.design.model.RouteDisplayLatency
import com.github.kr328.clash.design.model.RouteLatencyLabel
import org.junit.Assert.*
import org.junit.Test

class RouteDisplayLatencyTest {
    @Test fun directEndpointWinsOverWebsiteEvenWhenWebsiteAppearsFaster() {
        val result = RouteDisplayLatency.from(RouteLatencyLabel.Numeric, 90, 1000, 15, 1000)
        assertEquals(90, result.directMs)
        assertNull(result.proxyMs)
        assertEquals(RouteLatencyLabel.Numeric, result.direct)
    }

    @Test fun unsupportedFailedOrUnavailableCanShowOnlyAnExplicitProxyFallback() {
        for (status in listOf(RouteLatencyLabel.Unsupported, RouteLatencyLabel.Failed,
            RouteLatencyLabel.Unavailable, RouteLatencyLabel.Pending, RouteLatencyLabel.Unknown)) {
            val result = RouteDisplayLatency.from(status, 65535, 0, 123, 1000)
            assertNull(result.directMs)
            assertEquals(123, result.proxyMs)
            assertEquals(status, result.direct)
        }
    }

    @Test fun staleAndUnknownMeasurementsAndLocalActionsNeverBecomeFallback() {
        for (invalid in listOf(0, -1, 65535, 65536)) {
            assertNull(RouteDisplayLatency.from(RouteLatencyLabel.Failed, 65535, 0, invalid, 1000).proxyMs)
        }
        assertNull(RouteDisplayLatency.from(RouteLatencyLabel.Unsupported, 65535, 0, 60, 0).proxyMs)
        assertNull(RouteDisplayLatency.from(RouteLatencyLabel.Hidden, 65535, 0, 60, 1000).proxyMs)
        val expiredDirect = RouteDisplayLatency.from(RouteLatencyLabel.Numeric, 80, 0, 60, 1000)
        assertEquals(RouteLatencyLabel.Unknown, expiredDirect.direct)
        assertNull(expiredDirect.directMs)
        assertEquals(60, expiredDirect.proxyMs)
    }

    @Test fun pendingTailAloneDoesNotExpandADirectBatchIntoAProviderCheck() {
        val measured = RouteDisplayLatency.from(RouteLatencyLabel.Numeric, 40, 1000, 65535, 0)
        val pending = RouteDisplayLatency.from(RouteLatencyLabel.Pending, 65535, 0, 65535, 0)
        val group = List(32) { measured } + pending
        assertFalse(group.any { it.needsFallback })
        for (state in listOf(RouteLatencyLabel.Unsupported, RouteLatencyLabel.Failed, RouteLatencyLabel.Unavailable)) {
            val missing = RouteDisplayLatency.from(state, 65535, 0, 65535, 0)
            assertTrue((group + missing).any { it.needsFallback })
        }
    }

    @Test fun mixedGroupNeedsFallbackEvenWhenSeveralNodesHaveValidDirectResults() {
        val direct = RouteDisplayLatency.from(RouteLatencyLabel.Numeric, 38, 1000, 65535, 0)
        val unsupported = RouteDisplayLatency.from(RouteLatencyLabel.Unsupported, 65535, 0, 65535, 0)
        val failedWithProxy = RouteDisplayLatency.from(RouteLatencyLabel.Failed, 65535, 0, 100, 1000)
        val local = RouteDisplayLatency.from(RouteLatencyLabel.Hidden, 65535, 0, 65535, 0)
        assertTrue(listOf(direct, unsupported, failedWithProxy, local).any { it.needsFallback })
        assertFalse(listOf(direct, failedWithProxy, local).any { it.needsFallback })
    }

    @Test fun websiteFailureIsNotUnsupportedOrAnInventedDelay() {
        val failedProxy = RouteDisplayLatency.from(RouteLatencyLabel.Unsupported, 65535, 0, 65535, 1000, true)
        assertEquals(RouteLatencyLabel.Unsupported, failedProxy.direct)
        assertTrue(failedProxy.proxyFailed)
        assertNull(failedProxy.proxyMs)
        assertNull(failedProxy.directMs)
        assertTrue(failedProxy.needsFallback) // a later explicit gesture may retry
        assertFalse(RouteDisplayLatency.from(RouteLatencyLabel.Unsupported, 65535, 0, 65535, 0, true).proxyFailed)
        assertFalse(RouteDisplayLatency.from(RouteLatencyLabel.Hidden, 65535, 0, 65535, 1000, true).proxyFailed)
    }

    @Test fun endpointAndWebsiteFailureExpireIndependently() {
        fun reading(nodeTtl: Long, siteTtl: Long, siteMs: Int = 65535) =
            RouteDisplayLatency.from(RouteLatencyLabel.Numeric, 46, nodeTtl, siteMs, siteTtl, true)

        val both = reading(1000, 1000)
        assertTrue(both.proxyFailed)
        assertEquals(46, both.directMs)
        assertNull(both.proxyMs)
        assertTrue(both.needsFallback)
        assertFalse(reading(1000, 0).proxyFailed)
        assertFalse(reading(1000, 0).needsFallback)
        assertFalse(reading(1000, 1000, 72).proxyFailed)
        assertTrue(reading(0, 1000).proxyFailed)
        assertNull(reading(0, 1000).directMs)
    }
}
