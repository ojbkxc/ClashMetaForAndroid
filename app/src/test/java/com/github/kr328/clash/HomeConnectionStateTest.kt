package com.github.kr328.clash

import com.github.kr328.clash.design.model.HomeConnectionState
import com.github.kr328.clash.design.model.HomeConnectionState.*
import org.junit.Assert.assertEquals
import org.junit.Test

class HomeConnectionStateTest {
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

    @Test fun onboardingUsesOneSignInWithoutLockingOutImportedProfiles() {
        assertEquals(false, Loading.showAccountShortcut)
        assertEquals(false, SignIn.showAccountShortcut)
        assertEquals(true, state(hasProfile = true, loggedIn = false).showAccountShortcut)
        assertEquals(true, GetRoutes.showAccountShortcut)
    }

    @Test fun secondarySyncIsOnlyAvailableToAnAccountWhenTheHeroDoesNotHandleIt() {
        HomeConnectionState.values().forEach { state ->
            assertEquals(false, state.showSyncShortcut(loggedIn = false))
            assertEquals(state in setOf(Ready, Connecting, Connected, Disconnecting),
                state.showSyncShortcut(loggedIn = true))
        }
    }

    @Test fun pendingConnectionTransitionsNeverClaimSuccess() {
        assertEquals(Connecting, state(hasProfile = true, targetRunning = true))
        assertEquals(Connecting, state(running = true, targetRunning = true))
        assertEquals(Connected, state(running = true))
        assertEquals(Disconnecting, state(running = true, targetRunning = false))
        assertEquals(Disconnecting, state(hasProfile = true, targetRunning = false))
        assertEquals(Ready, state(hasProfile = true))
    }
}
