package com.github.kr328.clash

/**
 * A local snapshot, not a test of the selected node or external reachability.
 * Unknown is distinct from absent, so a timed-out read never tells users to reimport.
 */
internal data class ConnectionDiagnostic(
    val network: Network,
    val subscription: Subscription,
    val profileLoaded: Boolean,
) {
    enum class Network { Validated, Unverified, None, Unknown }
    enum class Subscription { Ready, Missing, Unknown }
    enum class NextStep { ConnectNetwork, ChooseSubscription, VerifyNetwork, TryConnecting, TryRoute, Refresh }

    fun nextStep(): NextStep = when {
        network == Network.None -> NextStep.ConnectNetwork
        subscription == Subscription.Missing -> NextStep.ChooseSubscription
        network == Network.Unverified -> NextStep.VerifyNetwork
        network == Network.Unknown || subscription == Subscription.Unknown -> NextStep.Refresh
        !profileLoaded -> NextStep.TryConnecting
        else -> NextStep.TryRoute
    }
}
