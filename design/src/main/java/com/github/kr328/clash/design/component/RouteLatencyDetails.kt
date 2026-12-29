package com.github.kr328.clash.design.component

import android.content.Context
import com.github.kr328.clash.core.model.Proxy
import com.github.kr328.clash.design.R
import com.github.kr328.clash.design.model.RouteDisplayLatency
import com.github.kr328.clash.design.model.RouteLatencyLabel

/** Shared, read-only node detail/accessibility text. Never used on the
 * numeric-only card face. Keep the independent website result when a fresh
 * direct reading wins the compact presentation. */
internal data class RouteLatencyDetails(val direct: String, val website: String) {
    fun text() = listOf(direct, website).filter { it.isNotBlank() }.joinToString("\n")
}

internal fun describeRouteLatency(
    context: Context,
    proxy: Proxy,
    display: RouteDisplayLatency = RouteDisplayLatency.from(
        RouteLatencyLabel.from(proxy.isGroup, proxy.nodeDelay, proxy.nodeDelayKind, proxy.nodeTestState, proxy.type),
        proxy.nodeDelay, proxy.nodeFreshForMs, proxy.delay, proxy.routeFreshForMs, proxy.routeTestFailed,
    ),
): RouteLatencyDetails {
    val direct = when (display.direct) {
        RouteLatencyLabel.Hidden -> ""
        RouteLatencyLabel.Numeric -> context.getString(
            if (proxy.nodeDelayKind == "tcp") R.string.node_tcp_latency_ms else R.string.node_quic_latency_ms,
            checkNotNull(display.directMs),
        )
        RouteLatencyLabel.Failed -> context.getString(R.string.route_rtt_failed)
        RouteLatencyLabel.Pending -> context.getString(R.string.route_rtt_pending)
        RouteLatencyLabel.Unsupported -> context.getString(R.string.route_rtt_unsupported)
        RouteLatencyLabel.Unavailable -> context.getString(R.string.route_rtt_unavailable)
        RouteLatencyLabel.Unknown -> context.getString(R.string.node_latency_unknown)
    }
    val website = when {
        display.direct == RouteLatencyLabel.Hidden -> ""
        display.proxyFailed -> context.getString(R.string.route_proxy_failed_description)
        proxy.delay in 1 until 0xffff && proxy.routeFreshForMs > 0 ->
            context.getString(R.string.route_proxy_latency_description, proxy.delay)
        else -> ""
    }
    return RouteLatencyDetails(direct, website)
}
