package com.github.kr328.clash.design.model

/** These switches describe saved intent, not a claim that VPN traffic is active. */
data class NetworkSettingsAvailability(
    val tunEnabled: Boolean,
    val running: Boolean,
    val filtersApps: Boolean,
) {
    val tunEditable get() = !running
    val tunOptionsEditable get() = tunEnabled && !running
    val appListEditable get() = tunEnabled && filtersApps
    val appListNeedsRestart get() = appListEditable && running

    companion object {
        /** Only used when the existing preference key has never been saved. */
        const val TUN_DEFAULT = false
    }
}
