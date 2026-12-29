package com.github.kr328.clash.design.model

/** Ordinary connections always use TUN; advanced options remain locked during an active session. */
data class NetworkSettingsAvailability(
    val running: Boolean,
    val filtersApps: Boolean,
) {
    val tunOptionsEditable get() = !running
    val appListEditable get() = true
    val appListNeedsRestart get() = running

}
