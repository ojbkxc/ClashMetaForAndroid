package com.github.kr328.clash.design.model

/** Display-only status. A failed direct RTT probe is not proof that a proxy is offline. */
enum class RouteLatencyLabel {
    Hidden, Numeric, Pending, Failed, Unsupported, Unknown;

    companion object {
        fun from(isGroup: Boolean, ms: Int, kind: String, status: String) = when {
            isGroup -> Hidden
            ms in 1 until 0xffff && (kind == "tcp" || kind == "quic") -> Numeric
            status == "pending" -> Pending
            status == "failed" -> Failed
            status == "unsupported" -> Unsupported
            else -> Unknown
        }
    }
}
