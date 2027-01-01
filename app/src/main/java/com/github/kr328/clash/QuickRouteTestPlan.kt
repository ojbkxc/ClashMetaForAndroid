package com.github.kr328.clash

import com.github.kr328.clash.core.model.ProxyGroup
import com.github.kr328.clash.design.model.RouteDisplayLatency
import com.github.kr328.clash.design.model.RouteLatencyLabel
import com.github.kr328.clash.design.model.RouteNodePresentation

/** Current engine rows, not old UI coverage, decide each explicit phase. */
internal data class QuickRouteTestPlan(
    val direct: Boolean,
    val fallback: Boolean,
    val overlap: Boolean = false,
) {
    companion object {
        fun from(group: ProxyGroup): QuickRouteTestPlan {
            var direct = false
            var fallback = false
            var websiteOnly = false
            for (node in RouteNodePresentation.measurementRows(group.proxies)) {
                val label = RouteLatencyLabel.from(node.isGroup, node.nodeDelay, node.nodeDelayKind,
                    node.nodeTestState, node.type)
                if (node.nodeTestId.isNotEmpty() && when (label) {
                        RouteLatencyLabel.Numeric, RouteLatencyLabel.Pending, RouteLatencyLabel.Failed -> true
                        else -> false
                    }) direct = true
                val display = RouteDisplayLatency.from(label, node.nodeDelay, node.nodeFreshForMs,
                    node.delay, node.routeFreshForMs, node.routeTestFailed)
                if (group.routeHealthAvailable && display.needsFallback) {
                    fallback = true
                    // A fresh direct result cannot fill an unsupported row.
                    // For a failed TCP probe, wait for its retest first.
                    if (label == RouteLatencyLabel.Unsupported) websiteOnly = true
                }
            }
            return QuickRouteTestPlan(direct, fallback, direct && websiteOnly)
        }

        /** An explicit Rust lightning action always measures the current eligible
         * website group; freshness is presentation state, not a dispatch gate. */
        suspend fun dispatchRustWebsite(group: ProxyGroup, dispatch: suspend () -> Unit): Boolean {
            if (!group.routeHealthAvailable || !RouteNodePresentation.measurementRows(group.proxies).any())
                return false
            dispatch()
            return true
        }

        // Only a throttled recent phase may still supplement missing results.
        // Busy/stale/errors must not launch another provider-wide check.
        fun canContinueAfterDirectError(message: String?): Boolean = message == "node_test_recent"
    }
}
