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

    /** Private import frame: 0 + exact nonempty primary, or 1 + fixed ASCII code.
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
            else -> Format
        }
    }
}
