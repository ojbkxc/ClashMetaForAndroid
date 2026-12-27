package com.github.kr328.clash.design.model

/** All new starts use TUN; old local-service readiness is still represented accurately. */
enum class HomeProxyScope {
    Local, Tun, Unknown;

    companion object {
        fun resolve(running: Boolean, activeTun: Boolean?): HomeProxyScope =
            if (!running) Tun else when (activeTun) {
                true -> Tun
                false -> Local
                null -> Unknown
            }
    }
}


/** Normal ready/confirmed TUN states need no troubleshooting chrome. */
object HomeHeroChrome {
    fun showIssueDetails(state: HomeConnectionState, scope: HomeProxyScope, connectionIssue: Boolean): Boolean =
        (state == HomeConnectionState.Ready && connectionIssue) ||
            (state == HomeConnectionState.Connected && scope != HomeProxyScope.Tun)

    fun showNetworkSettings(state: HomeConnectionState, scope: HomeProxyScope, connectionIssue: Boolean): Boolean =
        showIssueDetails(state, scope, connectionIssue)
}
