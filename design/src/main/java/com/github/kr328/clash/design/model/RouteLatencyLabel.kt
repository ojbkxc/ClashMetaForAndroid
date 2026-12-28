package com.github.kr328.clash.design.model

/** Display-only status. A failed direct RTT probe is not proof that a proxy is offline. */
enum class RouteLatencyLabel {
    Hidden, Numeric, Pending, Failed, Unsupported, Unavailable, Unknown;

    companion object {
        // Exact adapter type names from the pinned Mihomo constant.AdapterType.String.
        // These represent built-in routing actions, not remote server nodes.
        private val localActions = setOf("Direct", "Reject", "RejectDrop", "Compatible", "Pass", "PassRule", "Rematch", "Dns")

        fun isRemote(isGroup: Boolean, type: String) = !isGroup && type !in localActions

        fun from(isGroup: Boolean, ms: Int, kind: String, status: String, type: String = "") = when {
            !isRemote(isGroup, type) -> Hidden
            status == "pending" -> Pending
            status == "failed" -> Failed
            status == "unsupported" -> Unsupported
            status == "unavailable" -> Unavailable
            status == "measured" && ms in 1 until 0xffff && (kind == "tcp" || kind == "quic") -> Numeric
            else -> Unknown
        }
    }
}
