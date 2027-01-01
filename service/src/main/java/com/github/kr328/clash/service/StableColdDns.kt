package com.github.kr328.clash.service

/** Observe the current default; never select or bind a different network. */
internal fun <K : Any> readStableColdDns(
    active: () -> K?, eligible: (K) -> Boolean, servers: (K) -> List<String>?,
): List<String> {
    val network = active() ?: return emptyList()
    if (!eligible(network)) return emptyList()
    val snapshot = servers(network)?.distinct() ?: return emptyList()
    if (active() != network || !eligible(network)) return emptyList()
    if (servers(network)?.distinct() != snapshot || active() != network) return emptyList()
    return snapshot
}
