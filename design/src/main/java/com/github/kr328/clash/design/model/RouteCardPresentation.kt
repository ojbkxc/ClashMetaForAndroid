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
            else -> subtitle
        }
    }

    enum class BadgeKind {
        Hidden, Empty, DirectMs, ProxyMs, DirectFailed, WebsiteFailed, DirectMsWithWebsiteFailure
    }

    data class Badge(val kind: BadgeKind, val ms: Int? = null)

    fun badge(latency: RouteDisplayLatency): Badge = when {
        latency.direct == RouteLatencyLabel.Hidden -> Badge(BadgeKind.Hidden)
        latency.proxyFailed && latency.directMs != null ->
            Badge(BadgeKind.DirectMsWithWebsiteFailure, latency.directMs)
        latency.proxyFailed -> Badge(BadgeKind.WebsiteFailed)
        latency.directMs != null -> Badge(BadgeKind.DirectMs, latency.directMs)
        latency.proxyMs != null -> Badge(BadgeKind.ProxyMs, latency.proxyMs)
        latency.direct == RouteLatencyLabel.Failed -> Badge(BadgeKind.DirectFailed)
        // Unsupported, unavailable, pending and unknown all lack a measured value.
        // Their separate exact states remain in accessibility and the help text.
        else -> Badge(BadgeKind.Empty)
    }
}
