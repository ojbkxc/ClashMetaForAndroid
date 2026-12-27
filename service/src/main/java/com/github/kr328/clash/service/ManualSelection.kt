package com.github.kr328.clash.service

/** A stale tap must neither delete the previous selection nor write into a newly active profile. */
internal inline fun <P : Any> rememberAcceptedSelection(
    profile: P?, applyChoice: () -> Boolean, currentProfile: () -> P?, save: (P) -> Unit
): Boolean {
    if (!applyChoice()) return false
    if (profile != null && currentProfile() == profile) save(profile)
    return true
}

/** Active preference and successfully loaded core identity must both agree. */
internal fun <P : Any> canApplyManualSelection(active: P?, loaded: P?, runtimeReady: Boolean): Boolean =
    runtimeReady && active != null && active == loaded
