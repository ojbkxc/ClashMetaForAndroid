package com.github.kr328.clash.design.model

enum class HomeConnectionState {
    Loading, SignIn, GetRoutes, Syncing, Ready, Connecting, Connected, Disconnecting;

    enum class PrimaryAction { SignIn, Sync, Connect, Disconnect }

    // Pending transitions keep the same action in place, but never accept a tap.
    val primaryAction: PrimaryAction? get() = when (this) {
        Loading -> null
        SignIn -> PrimaryAction.SignIn
        GetRoutes, Syncing -> PrimaryAction.Sync
        Ready, Connecting -> PrimaryAction.Connect
        Connected, Disconnecting -> PrimaryAction.Disconnect
    }

    fun primaryActionEnabled(awaitingDispatch: Boolean = false): Boolean = !awaitingDispatch && when (this) {
        SignIn, GetRoutes, Ready, Connected -> true
        Loading, Syncing, Connecting, Disconnecting -> false
    }

    // The header always owns account access; the route-setup hero owns sync.
    fun showSyncShortcut(loggedIn: Boolean): Boolean = loggedIn && when (this) {
        Loading, SignIn, GetRoutes, Syncing -> false
        else -> true
    }

    companion object {
        fun resolve(
            loaded: Boolean,
            running: Boolean,
            hasProfile: Boolean,
            loggedIn: Boolean,
            syncing: Boolean,
            targetRunning: Boolean?,
        ): HomeConnectionState = when {
            !loaded -> Loading
            targetRunning == true -> Connecting
            targetRunning == false -> Disconnecting
            running -> Connected
            hasProfile -> Ready
            loggedIn && syncing -> Syncing
            loggedIn -> GetRoutes
            else -> SignIn
        }
    }
}
