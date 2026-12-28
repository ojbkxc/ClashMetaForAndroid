package com.github.kr328.clash.design.model

/**
 * Presentation of two distinct measurements. Endpoint RTT wins when available.
 * Website-through-proxy latency is useful only as an explicitly marked fallback.
 */
data class RouteDisplayLatency(val direct: RouteLatencyLabel, val directMs: Int?, val proxyMs: Int?, val proxyFailed: Boolean = false) {
    // A pending node can simply be waiting for the next bounded direct batch.
    // It must not trigger a provider-wide check on its own. But a confirmed
    // website failure is evidence for retrying on an explicit test even if
    // the independent endpoint reading has now expired.
    val needsFallback: Boolean get() = direct != RouteLatencyLabel.Hidden &&
        (proxyFailed || (direct != RouteLatencyLabel.Pending && directMs == null && proxyMs == null))

    companion object {
        fun from(
            direct: RouteLatencyLabel,
            nodeMs: Int,
            nodeFreshForMs: Long,
            routeMs: Int,
            routeFreshForMs: Long,
            routeTestFailed: Boolean = false,
        ): RouteDisplayLatency {
            if (direct == RouteLatencyLabel.Hidden) return RouteDisplayLatency(direct, null, null)
            val measured = direct == RouteLatencyLabel.Numeric && nodeMs in 1 until 0xffff && nodeFreshForMs > 0
            // A TCP handshake can succeed while a request through the proxy
            // fails. Keep both observations until their respective expiry.
            val failure = routeTestFailed && routeMs == 0xffff && routeFreshForMs > 0
            if (measured) return RouteDisplayLatency(direct, nodeMs, null, failure)
            val status = if (direct == RouteLatencyLabel.Numeric) RouteLatencyLabel.Unknown else direct
            val fallback = routeMs.takeIf { it in 1 until 0xffff && routeFreshForMs > 0 }
            return RouteDisplayLatency(status, null, fallback, failure)
        }
    }
}
