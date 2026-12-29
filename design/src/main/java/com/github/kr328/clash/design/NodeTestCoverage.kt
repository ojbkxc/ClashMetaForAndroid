package com.github.kr328.clash.design

import com.github.kr328.clash.design.model.RouteLatencyLabel

// Count the same direct-test states used by the row model; groups do not count as nodes.
data class NodeTestCoverage(val measured: Int, val pending: Int, val failed: Int, val unsupported: Int, val unavailable: Int, val unknown: Int) {
    val canProbe: Boolean get() = measured + pending + failed > 0
    val total: Int get() = measured + pending + failed + unsupported + unavailable + unknown

    companion object {
        fun from(states: Sequence<RouteLatencyLabel>): NodeTestCoverage {
            var measured = 0
            var pending = 0
            var failed = 0
            var unsupported = 0
            var unavailable = 0
            var unknown = 0
            for (state in states) when (state) {
                RouteLatencyLabel.Numeric -> measured++
                RouteLatencyLabel.Pending -> pending++
                RouteLatencyLabel.Failed -> failed++
                RouteLatencyLabel.Unsupported -> unsupported++
                RouteLatencyLabel.Unavailable -> unavailable++
                RouteLatencyLabel.Unknown -> unknown++
                RouteLatencyLabel.Hidden -> Unit
            }
            return NodeTestCoverage(measured, pending, failed, unsupported, unavailable, unknown)
        }
    }
}
