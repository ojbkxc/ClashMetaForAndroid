package com.github.kr328.clash.service

/** Finite private service-to-UI failure code; never treat arbitrary text as an action. */
object RustVpnStartIssue {
    const val NETWORK_SETTINGS = "vpn:rust:network-settings"

    fun needsRepair(dnsHijacking: Boolean, systemProxy: Boolean, tunStackMode: String): Boolean =
        !dnsHijacking || systemProxy || tunStackMode != "system"

    fun isNetworkSettings(engine: String, reason: String?): Boolean =
        engine == "rust" && reason == NETWORK_SETTINGS
}
