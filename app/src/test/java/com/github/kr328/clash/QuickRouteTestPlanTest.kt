package com.github.kr328.clash

import com.github.kr328.clash.core.model.Proxy
import com.github.kr328.clash.core.model.ProxyGroup
import com.github.kr328.clash.design.model.RouteNodePresentation
import org.junit.Assert.*
import org.junit.Test
import kotlinx.coroutines.runBlocking

class QuickRouteTestPlanTest {
    private fun row(
        state: String,
        directMs: Int = 65535,
        directKind: String = "",
        directFresh: Long = 0,
        proxyMs: Int = 65535,
        routeFresh: Long = 0,
        testId: String = "",
        type: String = "Hysteria2",
        isGroup: Boolean = false,
    ) = Proxy(name = "test", title = "test", subtitle = "", type = type, delay = proxyMs,
        isGroup = isGroup, nodeDelay = directMs, nodeDelayKind = directKind, nodeTestId = testId,
        nodeTestState = state, nodeFreshForMs = directFresh, routeFreshForMs = routeFresh)

    private fun plan(vararg rows: Proxy, available: Boolean = true) =
        QuickRouteTestPlan.from(ProxyGroup("Selector", rows.toList(), "", available))

    @Test fun currentNodeIdentityDrivesDirectPhaseForSupportedProtocols() {
        for (type in listOf("Hysteria2", "Vless", "AnyTLS")) {
            for (state in listOf("pending", "failed", "measured")) {
                val node = row(state, directMs = 73,
                    directKind = if (type == "Hysteria2") "quic" else "tcp", directFresh = 1000,
                    testId = "current", type = type)
                assertTrue(plan(node).direct)
                assertFalse(plan(node.copy(nodeTestId = "")).direct)
            }
        }
        assertFalse(plan(row("unavailable", testId = "old")).direct)
        assertFalse(plan(row("unsupported", testId = "old")).direct)
    }

    @Test fun fallbackNeedsRealGroupUrlAndMissingNonPendingMeasurement() {
        val missing = row("unsupported")
        val pending = row("pending", testId = "current")
        val measured = row("measured", 90, "quic", 1000, testId = "current")
        val failed = row("failed", proxyMs = 77, routeFresh = 1000, testId = "current")
        assertTrue(plan(missing).fallback)
        assertFalse(plan(missing, available = false).fallback)
        assertFalse(plan(pending).fallback)
        assertFalse(plan(measured, failed).fallback)
        assertTrue(plan(failed.copy(routeFreshForMs = 0L)).fallback)
        assertFalse(plan(row("unsupported", type = "Direct"), row("unsupported", isGroup = true)).fallback)
    }

    @Test fun overlapRequiresARealUncoveredWebsiteOnlyNodeAndDirectWork() {
        val tcp = row("pending", testId = "tcp", type = "Vless")
        val hy2 = row("unsupported")
        assertTrue(plan(tcp, hy2).overlap)
        assertFalse(plan(tcp, hy2, available = false).overlap)
        assertFalse(plan(hy2).overlap)
        assertFalse(plan(tcp, hy2.copy(delay = 155, routeFreshForMs = 2000)).overlap)
        assertFalse(plan(tcp, hy2.copy(name = "剩余流量：1 GB")).overlap)
        assertFalse(plan(tcp, row("failed", testId = "retry", type = "AnyTLS")).overlap)
        assertTrue(plan(tcp, hy2.copy(routeTestFailed = true, routeFreshForMs = 1000)).overlap)
    }

    @Test fun onlyRecentThrottleCanContinueAfterDirectError() {
        assertTrue(QuickRouteTestPlan.canContinueAfterDirectError("node_test_recent"))
        for (message in listOf(null, "", "node_changed", "node_batch_busy", "remote_error"))
            assertFalse(QuickRouteTestPlan.canContinueAfterDirectError(message))
    }

    @Test fun mixedGroupsIgnoreQuotaRowsWithoutLosingHintsOnlyGroups() {
        val hint = row("failed", testId = "alias", type = "AnyTLS").copy(name = "剩余流量：1 GB")
        val local = row("unsupported", type = "Direct")
        val group = row("unsupported", isGroup = true)
        val real = row("unsupported", proxyMs = 97, routeFresh = 1000).copy(name = "套餐到期-日本")
        assertEquals(QuickRouteTestPlan(false, false), plan(hint, group, local, real))
        assertEquals(QuickRouteTestPlan(true, true), plan(hint, group, local))
        val mixed = listOf(hint, group, local, real, hint.copy(name = "套餐到期: 2030-01-01"))
        assertEquals(listOf(real), RouteNodePresentation.measurementRows(mixed).toList())
        assertEquals(5, mixed.size)
    }

    @Test fun explicitRetestMayRetryFailedWebsiteDespiteFastTcp() {
        val real = row("measured", 24, "tcp", 1000, routeFresh = 500,
            testId = "current", type = "AnyTLS").copy(routeTestFailed = true)
        assertEquals(QuickRouteTestPlan(true, true), plan(real))
        assertFalse(plan(real.copy(routeFreshForMs = 0)).fallback)
        assertFalse(plan(real, available = false).fallback)
    }

    @Test fun pendingEndpointDoesNotSuppressKnownWebsiteFailureRetry() {
        val pending = row("pending", routeFresh = 1000, testId = "current", type = "AnyTLS")
        assertFalse(plan(pending).fallback)
        assertTrue(plan(pending.copy(routeTestFailed = true)).fallback)
        assertFalse(plan(pending.copy(routeTestFailed = true, routeFreshForMs = 0)).fallback)
        assertFalse(plan(pending.copy(routeTestFailed = true), available = false).fallback)
    }
    @Test fun rustExplicitWebsiteDispatchRetestsFreshAndMissingValues() = runBlocking {
        val missing = row("")
        val fresh = missing.copy(delay = 93, routeFreshForMs = 1000)
        var calls = 0
        for (node in listOf(missing, fresh)) {
            val group = ProxyGroup("Selector", listOf(node), "", true)
            assertTrue(QuickRouteTestPlan.dispatchRustWebsite(group) { calls++ })
        }
        assertEquals(2, calls)
    }

    @Test fun rustNoConfirmedTargetOrRemoteMembersDoesNotDispatch() = runBlocking {
        var calls = 0
        val node = row("")
        for (group in listOf(
            ProxyGroup("Selector", listOf(node), "", false),
            ProxyGroup("Selector", listOf(node.copy(type = "Direct"), node.copy(isGroup = true)), "", true),
            ProxyGroup("Selector", emptyList(), "", true)
        )) assertFalse(QuickRouteTestPlan.dispatchRustWebsite(group) { calls++ })
        assertEquals(0, calls)
    }

    @Test fun rustWebsiteFailureIsNotRetriedOrSwallowed() = runBlocking {
        var calls = 0
        val failure = IllegalStateException("synthetic")
        val group = ProxyGroup("Selector", listOf(row("")), "", true)
        try {
            QuickRouteTestPlan.dispatchRustWebsite(group) { calls++; throw failure }
            fail("failure swallowed")
        } catch (e: IllegalStateException) { assertSame(failure, e) }
        assertEquals(1, calls)
    }

}
