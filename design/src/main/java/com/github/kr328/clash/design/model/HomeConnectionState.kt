package com.github.kr328.clash.design.model

enum class HomeConnectionState {
    Loading, SignIn, GetRoutes, Syncing, Ready, Connecting, Connected, Disconnecting;

    // First-time setup has exactly one sign-in, and the route-setup hero owns sync.
    val showAccountShortcut: Boolean get() = this != Loading && this != SignIn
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
