package com.github.kr328.clash

import com.github.kr328.clash.design.model.HomeConnectionState as State
import com.github.kr328.clash.design.model.HomeHeroChrome
import com.github.kr328.clash.design.model.HomeProxyScope as Scope
import org.junit.Assert.*
import org.junit.Test

class HomeHeroChromeTest {
    @Test fun normalReadyAndConfirmedTunAreFreeOfTroubleshootingChrome() {
        assertFalse(HomeHeroChrome.showIssueDetails(State.Ready, Scope.Tun, false))
        assertFalse(HomeHeroChrome.showNetworkSettings(State.Ready, Scope.Tun, false))
        assertFalse(HomeHeroChrome.showIssueDetails(State.Connected, Scope.Tun, false))
        assertFalse(HomeHeroChrome.showNetworkSettings(State.Connected, Scope.Tun, true))
    }

    @Test fun unconfirmedOrLegacyServiceDoesNotLookLikeVerifiedTun() {
        for (scope in listOf(Scope.Local, Scope.Unknown)) {
            assertTrue(HomeHeroChrome.showIssueDetails(State.Connected, scope, false))
            assertTrue(HomeHeroChrome.showNetworkSettings(State.Connected, scope, false))
        }
    }

    @Test fun actualFailedReadyCanRecoverButOtherTransitionsStayQuiet() {
        assertTrue(HomeHeroChrome.showIssueDetails(State.Ready, Scope.Tun, true))
        assertTrue(HomeHeroChrome.showNetworkSettings(State.Ready, Scope.Tun, true))
        for (state in listOf(State.Loading, State.Connecting, State.Disconnecting, State.SignIn, State.GetRoutes, State.Syncing))
            assertFalse(HomeHeroChrome.showNetworkSettings(state, Scope.Unknown, true))
    }
}
