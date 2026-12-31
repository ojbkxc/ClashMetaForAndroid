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

/** A classified startup issue is not inferred from a missing readiness receipt. */
enum class HomeStartIssue { None, LegacyNetwork, RustNetwork, RustProfile, RustWebsiteRoutes, RustRuntime }

/** Normal ready/confirmed TUN states need no troubleshooting chrome. */
object HomeHeroChrome {
    fun unclassifiedIssue(rustPreview: Boolean): HomeStartIssue =
        if (rustPreview) HomeStartIssue.RustRuntime else HomeStartIssue.LegacyNetwork

    fun mergeRustIssue(current: HomeStartIssue, observed: HomeStartIssue): HomeStartIssue =
        if (observed == HomeStartIssue.None || observed == HomeStartIssue.LegacyNetwork) current
        else if (current == HomeStartIssue.None || current == HomeStartIssue.RustRuntime) observed
        else current

    /** Rust offline website restoration requires a live rule receipt today. */
    fun showPurposeRecovery(rustPreview: Boolean, loaded: Boolean, hasActiveProfile: Boolean,
                            running: Boolean, targetRunning: Boolean?, toggleRequested: Boolean): Boolean =
        !rustPreview && loaded && hasActiveProfile && !running && targetRunning == null && !toggleRequested

    fun showIssueDetails(state: HomeConnectionState, scope: HomeProxyScope, connectionIssue: HomeStartIssue): Boolean =
        (state == HomeConnectionState.Ready && connectionIssue != HomeStartIssue.None) ||
            (state == HomeConnectionState.Connected && scope != HomeProxyScope.Tun)

    fun showNetworkSettings(state: HomeConnectionState, scope: HomeProxyScope, connectionIssue: HomeStartIssue): Boolean =
        (state == HomeConnectionState.Ready && (connectionIssue == HomeStartIssue.LegacyNetwork || connectionIssue == HomeStartIssue.RustNetwork)) ||
            (state == HomeConnectionState.Connected && scope != HomeProxyScope.Tun)

    fun showProfiles(state: HomeConnectionState, connectionIssue: HomeStartIssue): Boolean =
        state == HomeConnectionState.Ready && (connectionIssue == HomeStartIssue.RustProfile || connectionIssue == HomeStartIssue.RustWebsiteRoutes)

    // Preserve the existing Go presentation contract and its tests.
    fun showIssueDetails(state: HomeConnectionState, scope: HomeProxyScope, connectionIssue: Boolean): Boolean =
        showIssueDetails(state, scope, if (connectionIssue) HomeStartIssue.LegacyNetwork else HomeStartIssue.None)

    fun showNetworkSettings(state: HomeConnectionState, scope: HomeProxyScope, connectionIssue: Boolean): Boolean =
        showNetworkSettings(state, scope, if (connectionIssue) HomeStartIssue.LegacyNetwork else HomeStartIssue.None)
}
