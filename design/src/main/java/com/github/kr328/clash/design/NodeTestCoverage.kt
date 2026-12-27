package com.github.kr328.clash.design

// Only direct observations; neither route URL health nor a proxy group is a measured node.
data class NodeTestCoverage(val measured: Int, val pending: Int, val failed: Int, val unsupported: Int) {
    val total: Int get() = measured + pending + failed + unsupported

    companion object {
        fun from(states: Sequence<String>): NodeTestCoverage {
            var measured = 0
            var pending = 0
            var failed = 0
            var unsupported = 0
            for (state in states) when (state) {
                "measured" -> measured++
                "pending" -> pending++
                "failed" -> failed++
                else -> unsupported++
            }
            return NodeTestCoverage(measured, pending, failed, unsupported)
        }
    }
}
