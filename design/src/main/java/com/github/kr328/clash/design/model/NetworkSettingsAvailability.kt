package com.github.kr328.clash.design.model

/** Ordinary connections always use TUN; edits remain locked during an active session. */
data class NetworkSettingsAvailability(
    val running: Boolean,
    val filtersApps: Boolean,
) {
    val tunOptionsEditable get() = !running
    val appListEditable get() = filtersApps
    val appListNeedsRestart get() = appListEditable && running

}
