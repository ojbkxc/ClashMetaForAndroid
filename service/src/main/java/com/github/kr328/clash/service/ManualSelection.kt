package com.github.kr328.clash.service

/** A stale tap must neither delete the previous selection nor write into a newly active profile. */
internal inline fun <P : Any> rememberAcceptedSelection(
    profile: P?, applyChoice: () -> Boolean, currentProfile: () -> P?, save: (P) -> Unit
): Boolean {
    if (!applyChoice()) return false
    if (profile != null && currentProfile() == profile) save(profile)
    return true
}
