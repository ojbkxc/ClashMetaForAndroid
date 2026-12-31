package com.github.kr328.clash.core

/** Finite wire codes only. Never expose source values or native parser text. */
internal object RustDnsDiagnostic {
    const val Format = "subscription:rust:format"

    fun reason(code: String): String? = when (code) {
        "dns_options" -> "subscription:rust:dns"
        "dns_enable" -> "subscription:rust:dns:enable"
        "dns_enhanced_mode" -> "subscription:rust:dns:enhanced-mode"
        "dns_fake_ip_range" -> "subscription:rust:dns:fake-ip-range"
        "dns_listen" -> "subscription:rust:dns:listen"
        "dns_ipv6" -> "subscription:rust:dns:ipv6"
        "dns_filter" -> "subscription:rust:dns:filter"
        "dns_nameserver" -> "subscription:rust:dns:nameserver"
        "dns_default_nameserver" -> "subscription:rust:dns:default-nameserver"
        "dns_proxy_server_nameserver" -> "subscription:rust:dns:proxy-server-nameserver"
        "dns_policy" -> "subscription:rust:dns:policy"
        else -> null
    }

    /** Private import frame: 0 + exact nonempty primary, 1 + fixed ASCII code, or 2 + bounded row/protocol/reason.
     * A null/unknown/malformed frame never becomes a writable configuration.
     * Caller owns and erases the frame bytes after consumption. */
    fun importFailure(frame: ByteArray?, maxPrimary: Int): String? {
        if (frame == null || frame.isEmpty()) return Format
        return when (frame[0].toInt()) {
            0 -> if (frame.size - 1 in 1..maxPrimary) null else Format
            1 -> {
                if (frame.size !in 2..64) return Format
                reason(String(frame, 1, frame.size - 1, Charsets.US_ASCII)) ?: Format
            }
            2 -> {
                if (frame.size != 5) return Format
                val row = ((frame[1].toInt() and 0xff) shl 8) or (frame[2].toInt() and 0xff)
                if (row !in 1..4096) return Format
                val protocol = when (frame[3].toInt()) {
                    0 -> "unknown"
                    1 -> "hysteria2"
                    2 -> "anytls"
                    3 -> "http"
                    4 -> "socks5"
                    else -> return Format
                }
                val reason = when (frame[4].toInt()) {
                    1 -> "unsupported-format"
                    2 -> "invalid-endpoint"
                    3 -> "invalid-parameters"
                    else -> return Format
                }
                "subscription:rust:node:$row:$protocol:$reason"
            }
            else -> Format
        }
    }
}
