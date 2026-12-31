package com.github.kr328.clash.service

/** Finite private service-to-UI failure codes. Never transmit arbitrary Rust exception text. */
object RustVpnStartIssue {
    const val WEBSITE_ROUTES = "subscription:rust:website-routes"
    const val NETWORK_SETTINGS = "vpn:rust:network-settings"
    const val PROFILE_MISSING = "vpn:rust:profile-missing"
    const val PROFILE_SELECTION = "vpn:rust:profile-selection"
    const val PROFILE_RELOAD = "vpn:rust:profile-reload"
    const val RUNTIME = "vpn:rust:runtime"

    enum class Kind { Network, Profile, Runtime }

    private val profileCodes = setOf(
        PROFILE_MISSING, PROFILE_SELECTION,
        "subscription:rust:credentials", "subscription:rust:protocol",
        "subscription:rust:rules", "subscription:rust:app-routes",
        WEBSITE_ROUTES, "subscription:rust:options",
        "subscription:rust:providers", "subscription:rust:dns", "subscription:rust:format",
        "subscription:rust:geo", "subscription:rust:loader",
        "subscription:rust:dns:enable",
        "subscription:rust:dns:enhanced-mode",
        "subscription:rust:dns:fake-ip-range",
        "subscription:rust:dns:listen",
        "subscription:rust:dns:ipv6",
        "subscription:rust:dns:filter",
        "subscription:rust:dns:nameserver",
        "subscription:rust:dns:default-nameserver",
        "subscription:rust:dns:proxy-server-nameserver",
        "subscription:rust:dns:policy",
        "subscription:storage:recovery", "subscription:storage",
    )
    private val runtimeCodes = setOf(PROFILE_RELOAD, "subscription:rust:core", RUNTIME)

    fun needsRepair(dnsHijacking: Boolean, systemProxy: Boolean, tunStackMode: String): Boolean =
        !dnsHijacking || systemProxy || tunStackMode != "system"

    fun isNetworkSettings(engine: String, reason: String?): Boolean =
        engine == "rust" && reason == NETWORK_SETTINGS

    fun isWebsiteRoutes(engine: String, reason: String?): Boolean =
        engine == "rust" && reason == WEBSITE_ROUTES

    // For a configuration load, preserve only exact known admission/receipt
    // failures. A native/attachment/unknown failure is not evidence of bad DNS.
    fun configurationReason(reason: String?): String =
        reason?.takeIf { it in profileCodes || it in runtimeCodes } ?: RUNTIME

    fun runtimeReason(reason: String?): String =
        if (reason == NETWORK_SETTINGS) NETWORK_SETTINGS else RUNTIME

    fun safeReason(reason: String?): String =
        if (reason == NETWORK_SETTINGS) NETWORK_SETTINGS else configurationReason(reason)

    fun classify(engine: String, reason: String?): Kind? {
        if (engine != "rust" || reason == null) return null
        return when (safeReason(reason)) {
            NETWORK_SETTINGS -> Kind.Network
            in profileCodes -> Kind.Profile
            else -> Kind.Runtime
        }
    }
}
