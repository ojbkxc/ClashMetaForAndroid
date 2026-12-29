package com.github.kr328.clash

/** Ephemeral identity of the route observed by one explicitly requested lookup. */
internal data class ExitIpHomeScope(
    val engine: String, val profile: String, val mode: String, val node: String?,
    val session: Long, val network: Long,
) {
    fun matches(other: ExitIpHomeScope): Boolean =
        node?.isNotBlank() == true && mode in setOf("Rule", "Global") &&
            session > 0L && this == other
}

/** IPv4 is always kept complete; compact IPv6 preserves both ends. */
internal fun compactHomeIp(ip: String): String =
    if (':' in ip && ip.length > 20) ip.take(10) + "…" + ip.takeLast(9) else ip
