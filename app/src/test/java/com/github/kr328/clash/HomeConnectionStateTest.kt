package com.github.kr328.clash

import com.github.kr328.clash.design.model.HomeConnectionState
import com.github.kr328.clash.design.model.HomeAccountPresentation
import com.github.kr328.clash.design.model.HomeConnectionState.*
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class HomeConnectionStateTest {
    @Test fun firstSetupRequiresConfirmedEmptyInventoryAndSignedOutState() {
        for (state in HomeConnectionState.values()) {
            assertFalse(state.isFirstSetup(null))
            assertFalse(state.isFirstSetup(false))
            assertEquals(state == SignIn, state.isFirstSetup(true))
        }
        assertFalse(SignIn.usesPowerControl)
        assertTrue(SignIn.primaryActionEnabled())
        assertFalse(SignIn.primaryActionEnabled(awaitingDispatch = true))
        // Setup import is an extra entry only for confirmed empty SignIn;
        // existing profiles and logged-in sync retain their current controls.
        assertFalse(Ready.isFirstSetup(true))
        assertFalse(GetRoutes.isFirstSetup(true))
        assertFalse(Connected.isFirstSetup(true))
    }

    private fun state(
        loaded: Boolean = true,
        running: Boolean = false,
        hasProfile: Boolean = false,
        loggedIn: Boolean = false,
        syncing: Boolean = false,
        targetRunning: Boolean? = null,
    ) = HomeConnectionState.resolve(loaded, running, hasProfile, loggedIn, syncing, targetRunning)

    @Test fun startsWithLoadingInsteadOfAGuessedAction() {
        assertEquals(Loading, state(loaded = false))
    }

    @Test fun signInIsAnOptionNotARequirementForAnImportedProfile() {
        assertEquals(SignIn, state())
        assertEquals(Ready, state(hasProfile = true))
    }

    @Test fun missingAccountRoutesCanBeSyncedAndRetried() {
        assertEquals(GetRoutes, state(loggedIn = true))
        assertEquals(Syncing, state(loggedIn = true, syncing = true))
        assertEquals(GetRoutes, state(loggedIn = true, syncing = false))
        assertEquals(SignIn, state(loggedIn = false, syncing = true))
    }

    @Test fun accountSyncDoesNotBlockAnAlreadyInstalledProfile() {
        assertEquals(Ready, state(hasProfile = true, loggedIn = true, syncing = true))
        assertEquals(Connected, state(running = true, loggedIn = true, syncing = true))
    }

    @Test fun headerNeverUsesStaleOrGuessedEmail() {
        assertEquals(null, HomeAccountPresentation.emailForDisplay(false, "old@example.org"))
        assertEquals(null, HomeAccountPresentation.emailForDisplay(true, ""))
        assertEquals(null, HomeAccountPresentation.emailForDisplay(true, "profile name"))
        assertEquals(null, HomeAccountPresentation.emailForDisplay(true, "unsafe@exa\nmple.org"))
        assertEquals("current@example.org", HomeAccountPresentation.emailForDisplay(true, " current@example.org "))
        assertEquals("another@example.org", HomeAccountPresentation.emailForDisplay(true, "another@example.org"))
    }

    @Test fun onlyTheCurrentAccountBoundProfileCanSuppressDuplicateEmail() {
        assertEquals(true, HomeAccountPresentation.profileRepeatsAccount(true, "user@example.org", "USER@example.org"))
        assertEquals(false, HomeAccountPresentation.profileRepeatsAccount(false, "user@example.org", "user@example.org"))
        assertEquals(false, HomeAccountPresentation.profileRepeatsAccount(true, "My local profile", "user@example.org"))
        assertEquals(false, HomeAccountPresentation.profileRepeatsAccount(true, "old@example.org", null))
    }

    @Test fun authRejectionIsNotInferredFromUnrelatedFailures() {
        for (msg in listOf("HTTP 401", "HTTP 403", "subscription:http:401", "subscription:http:403")) {
            assertEquals(true, HomeAccountPresentation.authorizationRejected(msg))
        }
        for (msg in listOf(null, "panel:invalid", "subscription:network", "HTTP 503", "Account changed")) {
            assertEquals(false, HomeAccountPresentation.authorizationRejected(msg))
        }
    }

    @Test fun onlyBoundConfirmedPackageIsDisplayedAndNeverRepeatsEmail() {
        assertEquals("Annual Premium", HomeAccountPresentation.boundPlanName(true, " Annual Premium ", "u@example.org"))
        assertEquals(null, HomeAccountPresentation.boundPlanName(false, "Annual Premium", "u@example.org"))
        assertEquals(null, HomeAccountPresentation.boundPlanName(true, null, "u@example.org"))
        assertEquals(null, HomeAccountPresentation.boundPlanName(true, "U@EXAMPLE.ORG", "u@example.org"))
    }

    @Test fun secondarySyncIsOnlyAvailableToAnAccountWhenTheHeroDoesNotHandleIt() {
        HomeConnectionState.values().forEach { state ->
            assertEquals(false, state.showSyncShortcut(loggedIn = false))
            assertEquals(state in setOf(Ready, Connecting, Connected, Disconnecting),
                state.showSyncShortcut(loggedIn = true))
        }
    }

    @Test fun primaryActionDoesNotMoveOrAcceptTapsDuringTransition() {
        assertEquals(Ready.primaryAction, Connecting.primaryAction)
        assertEquals(Connected.primaryAction, Disconnecting.primaryAction)
        assertEquals(GetRoutes.primaryAction, Syncing.primaryAction)
        assertEquals(null, Loading.primaryAction)
        for (state in listOf(Loading, Connecting, Disconnecting, Syncing)) {
            assertEquals(false, state.primaryActionEnabled())
        }
        for (state in listOf(Ready, Connected, GetRoutes, SignIn)) {
            assertEquals(true, state.primaryActionEnabled())
        }
        assertEquals(false, Ready.primaryActionEnabled(awaitingDispatch = true))
        assertEquals(false, Connected.primaryActionEnabled(awaitingDispatch = true))
        // A refused start or timeout can restore the same state without a new title.
        assertEquals(true, Ready.primaryActionEnabled(awaitingDispatch = false))
        assertEquals(true, Connected.primaryActionEnabled(awaitingDispatch = false))
    }

    @Test fun pendingConnectionTransitionsNeverClaimSuccess() {
        assertEquals(Connecting, state(hasProfile = true, targetRunning = true))
        assertEquals(Connecting, state(running = true, targetRunning = true))
        assertEquals(Connected, state(running = true))
        assertEquals(Disconnecting, state(running = true, targetRunning = false))
        assertEquals(Disconnecting, state(hasProfile = true, targetRunning = false))
        assertEquals(Ready, state(hasProfile = true))
    }
    @Test fun connectionPowerAndSetupPillNeverCoexist() {
        for (state in HomeConnectionState.values()) {
            assertEquals(state in setOf(Ready, Connecting, Connected, Disconnecting), state.usesPowerControl)
            assertEquals(state in setOf(SignIn, GetRoutes, Syncing), state.showsSetupAction)
            assertFalse(state.usesPowerControl && state.showsSetupAction)
        }
    }

    @Test fun powerClickOnlyWhenReadyOrConnectedAndNotAlreadyDispatched() {
        for (state in HomeConnectionState.values()) {
            assertEquals(state == Ready || state == Connected, state.powerActionEnabled())
            assertFalse(state.powerActionEnabled(awaitingDispatch = true))
        }
    }
}
