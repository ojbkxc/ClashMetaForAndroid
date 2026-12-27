package com.github.kr328.clash.design.model

/** The stored switch describes intent. A pending mutation always requests cleanup on retry. */
object RootCleanupPolicy {
    fun nextEnabled(savedEnabled: Boolean, cleanupPending: Boolean): Boolean =
        !savedEnabled && !cleanupPending

    // No verified, app-owned listener contract for new Root features in this release.
    fun canInteract(authorized: Boolean, busy: Boolean, savedEnabled: Boolean, cleanupPending: Boolean): Boolean =
        authorized && !busy && (savedEnabled || cleanupPending)

    fun maySaveSwitch(operationVerified: Boolean): Boolean = operationVerified
}
