package com.github.kr328.clash.design.model

enum class HomeConnectionState {
    Loading, SignIn, GetRoutes, Syncing, Ready, Connecting, Connected, Disconnecting;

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
