package com.github.kr328.clash

import com.github.kr328.clash.ConnectionDiagnostic.Network
import com.github.kr328.clash.ConnectionDiagnostic.NextStep
import com.github.kr328.clash.ConnectionDiagnostic.Subscription
import org.junit.Assert.assertEquals
import org.junit.Test

class ConnectionDiagnosticTest {
    @Test
    fun noNetworkTakesPriority() {
        assertEquals(
            NextStep.ConnectNetwork,
            ConnectionDiagnostic(Network.None, Subscription.Missing, false).nextStep(),
        )
    }

    @Test
    fun distinguishMissingSubscriptionFromUnavailableRead() {
        assertEquals(
            NextStep.ChooseSubscription,
            ConnectionDiagnostic(Network.Validated, Subscription.Missing, false).nextStep(),
        )
        assertEquals(
            NextStep.Refresh,
            ConnectionDiagnostic(Network.Validated, Subscription.Unknown, false).nextStep(),
        )
    }

    @Test
    fun distinguishUnvalidatedNetworkAndUnknownRead() {
        assertEquals(
            NextStep.VerifyNetwork,
            ConnectionDiagnostic(Network.Unverified, Subscription.Ready, false).nextStep(),
        )
        assertEquals(
            NextStep.Refresh,
            ConnectionDiagnostic(Network.Unknown, Subscription.Ready, true).nextStep(),
        )
    }

    @Test
    fun configLoadNeverImpliesRouteWorks() {
        assertEquals(
            NextStep.TryConnecting,
            ConnectionDiagnostic(Network.Validated, Subscription.Ready, false).nextStep(),
        )
        assertEquals(
            NextStep.TryRoute,
            ConnectionDiagnostic(Network.Validated, Subscription.Ready, true).nextStep(),
        )
    }
}
