package com.github.kr328.clash.design.model

/** Compact display labels only. The original proxy type and authored subtitle remain intact. */
object RouteCardPresentation {
    fun protocolSubtitle(type: String, subtitle: String): String {
        // A user-supplied subtitle pattern may carry arbitrary route metadata.
        // Only normalize the stock protocol label, never replace authored metadata.
        if (subtitle.isNotBlank() && !subtitle.equals(type, ignoreCase = true)) return subtitle
        return when {
            type.equals("AnyTLS", ignoreCase = true) -> "AnyTLS"
            type.equals("Hysteria2", ignoreCase = true) -> "HY2"
            type.equals("Vless", ignoreCase = true) -> "VLESS"
            else -> subtitle.ifBlank { type }
        }
    }

    // Preserve measurement provenance for callers/details; the Canvas uses
    // the same numeric format for both, and never paints a missing status.
    enum class BadgeKind { Hidden, DirectMs, ProxyMs }

    data class Badge(val kind: BadgeKind, val ms: Int? = null)

    fun badge(latency: RouteDisplayLatency): Badge {
        if (latency.direct == RouteLatencyLabel.Hidden) return Badge(BadgeKind.Hidden)
        val direct = latency.directMs?.takeIf { latency.direct == RouteLatencyLabel.Numeric && it in 1 until 0xffff }
        if (direct != null) return Badge(BadgeKind.DirectMs, direct)
        val proxy = latency.proxyMs?.takeIf { !latency.proxyFailed && it in 1 until 0xffff }
        if (proxy != null) return Badge(BadgeKind.ProxyMs, proxy)
        return Badge(BadgeKind.Hidden)
    }
}
